use std::sync::atomic::AtomicUsize;

use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    pki_types::{CertificateDer, ServerName, UnixTime},
    DigitallySignedStruct, SignatureScheme,
};
use serde_json::{json, Value};
use tokio_rustls::{client::TlsStream, TlsConnector};

use super::*;

/// Trusts exactly one certificate, the way the phone does.
#[derive(Debug)]
struct Pinned(String);

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if URL_SAFE_NO_PAD.encode(Sha256::digest(cert)) == self.0 {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General("wrong certificate".into()))
        }
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let p = rustls::crypto::aws_lc_rs::default_provider();
        rustls::crypto::verify_tls12_signature(m, c, d, &p.signature_verification_algorithms)
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let p = rustls::crypto::aws_lc_rs::default_provider();
        rustls::crypto::verify_tls13_signature(m, c, d, &p.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::aws_lc_rs::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

type Phone = TlsStream<TcpStream>;

async fn dial(port: u16, pin: &str) -> io::Result<Phone> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pinned(pin.into())))
        .with_no_client_auth();
    let tcp = TcpStream::connect(("127.0.0.1", port)).await?;
    TlsConnector::from(Arc::new(config)).connect("pastehop".try_into().unwrap(), tcp).await
}

async fn say(phone: &mut Phone, message: Value) {
    let body = message.to_string();
    phone.write_u32(body.len() as u32).await.unwrap();
    phone.write_all(body.as_bytes()).await.unwrap();
    phone.flush().await.unwrap();
}

async fn hear(phone: &mut Phone) -> io::Result<Value> {
    timeout(Duration::from_secs(3), async {
        let len = phone.read_u32().await?;
        let mut body = vec![0; len as usize];
        phone.read_exact(&mut body).await?;
        Ok(serde_json::from_slice(&body)?)
    })
    .await
    .map_err(|_| io::ErrorKind::TimedOut)?
}

struct Pc {
    link: Arc<Link>,
    port: u16,
    delivered: Arc<AtomicUsize>,
    path: std::path::PathBuf,
}

impl Drop for Pc {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

async fn pc() -> Pc {
    let path = std::env::temp_dir().join(format!("pastehop-test-{}.json", secret(9)));
    let store = Arc::new(Store::open(path.clone()).unwrap());
    let delivered = Arc::new(AtomicUsize::new(0));
    let count = delivered.clone();
    let on_event = Box::new(move |e| {
        if e == Event::Delivered {
            count.fetch_add(1, Ordering::Relaxed);
        }
    });
    let link = Link::new(store, "Test PC".into(), on_event).unwrap();
    link.start(0).await.unwrap();
    let port = link.port();
    Pc { link, port, delivered, path }
}

fn code_from(uri: &str) -> String {
    uri.split("&c=").nth(1).unwrap().to_string()
}

/// Pairs a phone and returns its live connection with its id and token.
async fn pair(pc: &Pc) -> (Phone, String, String) {
    let code = code_from(&pc.link.begin_pairing());
    let mut phone = dial(pc.port, &pc.link.pin).await.unwrap();
    say(&mut phone, json!({"t":"pair","code":code,"name":"Pixel"})).await;
    let reply = hear(&mut phone).await.unwrap();
    assert_eq!(reply["t"], "paired");
    let get = |k: &str| reply[k].as_str().unwrap().to_string();
    (phone, get("device"), get("token"))
}

async fn until(what: impl Fn() -> bool) {
    timeout(Duration::from_secs(3), async {
        while !what() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("condition was never met");
}

#[tokio::test]
async fn sends_text_exactly_as_copied() {
    let pc = pc().await;
    let (mut phone, id, _) = pair(&pc).await;
    until(|| pc.link.is_connected(&id)).await;

    let caption = "New drop 🔥\r\n\r\nجمعہ مبارک \"quotes\" \\ #reels\n".repeat(200);
    let expected = caption.clone();
    let phone_side = tokio::spawn(async move {
        let clip = hear(&mut phone).await.unwrap();
        say(&mut phone, json!({"t":"ack","id":clip["id"],"ok":true})).await;
        (clip["text"].as_str().unwrap().to_string(), phone)
    });
    assert_eq!(pc.link.send(&caption).await, Outcome::Sent);
    assert_eq!(phone_side.await.unwrap().0, expected);
}

#[tokio::test]
async fn wrong_code_is_refused_and_codes_work_once() {
    let pc = pc().await;
    let code = code_from(&pc.link.begin_pairing());

    let mut stranger = dial(pc.port, &pc.link.pin).await.unwrap();
    say(&mut stranger, json!({"t":"pair","code":"guess","name":"X"})).await;
    assert_eq!(hear(&mut stranger).await.unwrap()["t"], "denied");

    for expected in ["paired", "denied"] {
        let mut phone = dial(pc.port, &pc.link.pin).await.unwrap();
        say(&mut phone, json!({"t":"pair","code":code,"name":"X"})).await;
        assert_eq!(hear(&mut phone).await.unwrap()["t"], expected);
    }
}

#[tokio::test]
async fn pairing_is_closed_until_opened() {
    let pc = pc().await;
    let code = code_from(&pc.link.begin_pairing());
    pc.link.end_pairing();
    let mut phone = dial(pc.port, &pc.link.pin).await.unwrap();
    say(&mut phone, json!({"t":"pair","code":code,"name":"X"})).await;
    assert_eq!(hear(&mut phone).await.unwrap()["t"], "denied");
}

#[tokio::test]
async fn token_is_required_to_reconnect() {
    let pc = pc().await;
    let (phone, id, token) = pair(&pc).await;
    drop(phone);

    let mut fake = dial(pc.port, &pc.link.pin).await.unwrap();
    say(&mut fake, json!({"t":"hello","device":id,"token":"nope","name":"X"})).await;
    assert_eq!(hear(&mut fake).await.unwrap()["t"], "denied");

    let mut real = dial(pc.port, &pc.link.pin).await.unwrap();
    say(&mut real, json!({"t":"hello","device":id,"token":token,"name":"Pixel 8"})).await;
    assert_eq!(hear(&mut real).await.unwrap()["t"], "welcome");
    assert_eq!(pc.link.store.get().devices[0].name, "Pixel 8");
}

#[tokio::test]
async fn saved_file_never_holds_the_token() {
    let pc = pc().await;
    let (_phone, _, token) = pair(&pc).await;
    assert!(!std::fs::read_to_string(&pc.path).unwrap().contains(&token));
}

#[tokio::test]
async fn impostor_pc_is_rejected_by_the_phone() {
    let (real, impostor) = (pc().await, pc().await);
    assert!(dial(impostor.port, &real.link.pin).await.is_err());
}

#[tokio::test]
async fn removed_phone_is_cut_off_and_stays_out() {
    let pc = pc().await;
    let (mut phone, id, token) = pair(&pc).await;
    until(|| pc.link.is_connected(&id)).await;
    pc.link.remove(&id).unwrap();
    assert!(hear(&mut phone).await.is_err());
    assert_eq!(pc.link.send("secret").await, Outcome::NotPaired);

    let mut again = dial(pc.port, &pc.link.pin).await.unwrap();
    say(&mut again, json!({"t":"hello","device":id,"token":token,"name":"X"})).await;
    assert_eq!(hear(&mut again).await.unwrap()["t"], "denied");
}

#[tokio::test]
async fn held_text_arrives_when_the_phone_returns() {
    let pc = pc().await;
    let (phone, id, token) = pair(&pc).await;
    until(|| pc.link.is_connected(&id)).await;
    drop(phone);
    until(|| !pc.link.is_connected(&id)).await;

    assert_eq!(pc.link.send("old").await, Outcome::Waiting);
    assert_eq!(pc.link.send("new").await, Outcome::Waiting);

    let mut phone = dial(pc.port, &pc.link.pin).await.unwrap();
    say(&mut phone, json!({"t":"hello","device":id,"token":token,"name":"X"})).await;
    assert_eq!(hear(&mut phone).await.unwrap()["t"], "welcome");
    let clip = hear(&mut phone).await.unwrap();
    assert_eq!(clip["text"], "new");
    say(&mut phone, json!({"t":"ack","id":clip["id"],"ok":true})).await;
    until(|| pc.delivered.load(Ordering::Relaxed) == 1).await;
    assert!(lock(&pc.link.pending).is_none());
}

#[tokio::test]
async fn held_text_is_forgotten_after_its_time() {
    let pc = pc().await;
    let (phone, id, _) = pair(&pc).await;
    until(|| pc.link.is_connected(&id)).await;
    drop(phone);
    until(|| !pc.link.is_connected(&id)).await;
    assert_eq!(pc.link.send("private").await, Outcome::Waiting);
    pc.link.forget_expired();
    assert!(lock(&pc.link.pending).is_some(), "still inside its two minutes");
    lock(&pc.link.pending).as_mut().unwrap().until = Instant::now();
    pc.link.forget_expired();
    assert!(lock(&pc.link.pending).is_none());
}

#[tokio::test]
async fn silent_phone_counts_as_not_sent() {
    let pc = pc().await;
    let (_phone, id, _) = pair(&pc).await;
    until(|| pc.link.is_connected(&id)).await;
    assert_eq!(pc.link.send("hello?").await, Outcome::Waiting);
    assert!(!pc.link.is_connected(&id));
}

#[tokio::test]
async fn oversized_first_message_is_dropped() {
    let pc = pc().await;
    let mut phone = dial(pc.port, &pc.link.pin).await.unwrap();
    phone.write_u32(50_000_000).await.unwrap();
    phone.flush().await.unwrap();
    assert!(hear(&mut phone).await.is_err());
}
