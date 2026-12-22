//! The connection between this PC and paired phones. See docs/PROTOCOL.md.
//!
//! The phone dials the PC over TLS and checks the certificate against the
//! fingerprint it scanned from the QR code. The PC checks the phone's token.
//! Text goes out only when `send` is called.

use std::{
    collections::HashMap,
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{
        atomic::{AtomicU16, AtomicU64, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream, UdpSocket},
    sync::{mpsc, oneshot, Semaphore},
    time::timeout,
};
use tokio_rustls::TlsAcceptor;

use crate::store::{Device, Store};

pub const PORT: u16 = 47821;
/// Android refuses clipboard items much bigger than this.
pub const MAX_TEXT: usize = 200 * 1024;
pub const PAIRING_TTL: Duration = Duration::from_secs(300);
const PENDING_TTL: Duration = Duration::from_secs(120);
const ACK_WAIT: Duration = Duration::from_secs(4);
const AUTH_WAIT: Duration = Duration::from_secs(10);
const PING_EVERY: Duration = Duration::from_secs(30);
const SILENCE_LIMIT: Duration = Duration::from_secs(75);
/// Before a phone has proved who it is, it may only send small messages.
const MAX_FRAME_UNKNOWN: usize = 4 * 1024;
const MAX_FRAME_KNOWN: usize = 64 * 1024;
const MAX_UNKNOWN_CONNECTIONS: usize = 16;

#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
enum FromPhone {
    Pair { code: String, name: String },
    Hello { device: String, token: String, name: String },
    Ack { id: u64, ok: bool },
    Pong,
}

#[derive(Serialize)]
#[serde(tag = "t", rename_all = "lowercase")]
enum ToPhone<'a> {
    Paired { device: &'a str, token: &'a str, pc: &'a str },
    Welcome { pc: &'a str },
    Denied,
    Clip { id: u64, text: &'a str },
    Ping,
}

struct Job {
    text: Arc<str>,
    done: Option<oneshot::Sender<bool>>,
}

struct Session {
    serial: u64,
    jobs: mpsc::Sender<Job>,
}

struct Pairing {
    code: String,
    until: Instant,
}

struct Pending {
    text: Arc<str>,
    until: Instant,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Sent,
    /// No phone answered. The text is held in memory for two minutes.
    Waiting,
    NotPaired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Paired phones or their connections changed.
    Changed,
    Paired,
    /// Held text reached a phone that came back.
    Delivered,
}

type OnEvent = Box<dyn Fn(Event) + Send + Sync>;

pub struct Link {
    store: Arc<Store>,
    acceptor: TlsAcceptor,
    pin: String,
    pc_name: String,
    port: AtomicU16,
    counter: AtomicU64,
    sessions: Mutex<HashMap<String, Session>>,
    pairing: Mutex<Option<Pairing>>,
    pending: Mutex<Option<Pending>>,
    unknown: Arc<Semaphore>,
    on_event: OnEvent,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn secret(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("system random numbers are unavailable");
    URL_SAFE_NO_PAD.encode(buf)
}

fn hash(value: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(value.as_bytes()))
}

fn same(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

fn clean_name(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
    let name = name.trim();
    if name.is_empty() { "Phone".into() } else { name.into() }
}

impl Link {
    pub fn new(store: Arc<Store>, pc_name: String, on_event: OnEvent) -> io::Result<Arc<Self>> {
        let (cert, key) = store.identity();
        let pin = URL_SAFE_NO_PAD.encode(Sha256::digest(&cert));
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(io::Error::other)?
            .with_no_client_auth()
            .with_single_cert(
                vec![cert.into()],
                rustls::pki_types::PrivatePkcs8KeyDer::from(key).into(),
            )
            .map_err(io::Error::other)?;
        Ok(Arc::new(Self {
            store,
            acceptor: TlsAcceptor::from(Arc::new(config)),
            pin,
            pc_name,
            port: AtomicU16::new(0),
            counter: AtomicU64::new(1),
            sessions: Mutex::default(),
            pairing: Mutex::default(),
            pending: Mutex::default(),
            unknown: Arc::new(Semaphore::new(MAX_UNKNOWN_CONNECTIONS)),
            on_event,
        }))
    }

    /// Starts listening. Uses another free port if the usual one is taken.
    pub async fn start(self: &Arc<Self>, port: u16) -> io::Result<()> {
        let any = |p| SocketAddr::from((Ipv4Addr::UNSPECIFIED, p));
        let listener = match TcpListener::bind(any(port)).await {
            Ok(l) => l,
            Err(_) => TcpListener::bind(any(0)).await?,
        };
        self.port.store(listener.local_addr()?.port(), Ordering::Relaxed);

        let link = self.clone();
        tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((stream, _)) => {
                        // Too many strangers at once: drop the newcomer.
                        let Ok(permit) = link.unknown.clone().try_acquire_owned() else { continue };
                        let link = link.clone();
                        tokio::spawn(async move {
                            let _ = link.serve(stream, permit).await;
                        });
                    }
                    Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
                }
            }
        });

        let link = self.clone();
        tokio::spawn(async move {
            // Finding the PC again after its address changes is a convenience,
            // so a busy port here is not fatal.
            if let Ok(socket) = UdpSocket::bind(any(PORT)).await {
                link.answer_searches(socket).await;
            }
        });
        Ok(())
    }

    pub fn port(&self) -> u16 {
        self.port.load(Ordering::Relaxed)
    }

    /// A phone that lost us broadcasts the start of our fingerprint; we answer with our port.
    async fn answer_searches(&self, socket: UdpSocket) {
        #[derive(Deserialize)]
        struct Search {
            find: String,
        }
        let me = &self.pin[..16];
        let mut buf = [0u8; 256];
        loop {
            let Ok((n, from)) = socket.recv_from(&mut buf).await else {
                // Windows reports earlier unreachable replies as receive errors.
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            };
            let Ok(search) = serde_json::from_slice::<Search>(&buf[..n]) else { continue };
            if search.find == me {
                let reply = format!(r#"{{"found":"{me}","port":{}}}"#, self.port());
                let _ = socket.send_to(reply.as_bytes(), from).await;
            }
        }
    }

    /// Opens pairing for five minutes and returns what the QR code should say.
    pub fn begin_pairing(&self) -> String {
        let code = secret(16);
        let hosts: Vec<String> = local_addresses().iter().map(|a| a.to_string()).collect();
        let uri = format!(
            "pastehop://pair?v=1&h={}&p={}&f={}&c={}",
            hosts.join(","),
            self.port(),
            self.pin,
            code
        );
        *lock(&self.pairing) = Some(Pairing { code, until: Instant::now() + PAIRING_TTL });
        uri
    }

    pub fn end_pairing(&self) {
        *lock(&self.pairing) = None;
    }

    pub fn is_connected(&self, device: &str) -> bool {
        lock(&self.sessions).contains_key(device)
    }

    pub fn remove(&self, device: &str) -> io::Result<()> {
        self.store.update(|s| s.devices.retain(|d| d.id != device))?;
        lock(&self.sessions).remove(device);
        (self.on_event)(Event::Changed);
        Ok(())
    }

    /// Sends text to every connected phone and waits until one confirms it.
    pub async fn send(&self, text: &str) -> Outcome {
        if self.store.get().devices.is_empty() {
            return Outcome::NotPaired;
        }
        let text: Arc<str> = text.into();
        // Newer text always replaces anything still being held.
        *lock(&self.pending) = None;

        let targets: Vec<(String, u64, mpsc::Sender<Job>)> = lock(&self.sessions)
            .iter()
            .map(|(id, s)| (id.clone(), s.serial, s.jobs.clone()))
            .collect();
        let mut waits = tokio::task::JoinSet::new();
        for (id, serial, jobs) in targets {
            let text = text.clone();
            waits.spawn(async move {
                let (done, confirmed) = oneshot::channel();
                let ok = async {
                    jobs.send(Job { text, done: Some(done) }).await.ok()?;
                    confirmed.await.ok()
                };
                let ok = matches!(timeout(ACK_WAIT, ok).await, Ok(Some(true)));
                (id, serial, ok)
            });
        }
        let mut sent = false;
        while let Some(result) = waits.join_next().await {
            let Ok((id, serial, ok)) = result else { continue };
            if ok {
                sent = true;
            } else {
                // The phone went quiet without hanging up. Let it dial in again.
                self.drop_session(&id, serial);
            }
        }
        if sent {
            return Outcome::Sent;
        }
        *lock(&self.pending) = Some(Pending { text, until: Instant::now() + PENDING_TTL });
        Outcome::Waiting
    }

    /// Clears held text once its two minutes are up.
    pub fn forget_expired(&self) {
        let now = Instant::now();
        let mut pending = lock(&self.pending);
        if pending.as_ref().is_some_and(|p| p.until <= now) {
            *pending = None;
        }
    }

    fn drop_session(&self, device: &str, serial: u64) {
        let mut sessions = lock(&self.sessions);
        if sessions.get(device).is_some_and(|s| s.serial == serial) {
            sessions.remove(device);
            drop(sessions);
            (self.on_event)(Event::Changed);
        }
    }

    async fn serve(
        self: Arc<Self>,
        stream: TcpStream,
        permit: tokio::sync::OwnedSemaphorePermit,
    ) -> io::Result<()> {
        stream.set_nodelay(true)?;
        let (mut tls, device) = timeout(AUTH_WAIT, async {
            let mut tls = self.acceptor.accept(stream).await?;
            let first: FromPhone = read_frame(&mut tls, MAX_FRAME_UNKNOWN).await?;
            let device = self.admit(&mut tls, first).await?;
            Ok::<_, io::Error>((tls, device))
        })
        .await
        .map_err(|_| io::ErrorKind::TimedOut)??;
        drop(permit);

        let serial = self.counter.fetch_add(1, Ordering::Relaxed);
        let (jobs_in, mut jobs) = mpsc::channel::<Job>(8);
        {
            // Check and insert together, so a phone removed a moment ago cannot slip in.
            let mut sessions = lock(&self.sessions);
            if !self.store.get().devices.iter().any(|d| d.id == device) {
                return Ok(());
            }
            sessions.insert(device.clone(), Session { serial, jobs: jobs_in.clone() });
        }
        (self.on_event)(Event::Changed);

        let held = lock(&self.pending).take().filter(|p| p.until > Instant::now());
        if let Some(held) = held {
            let (done, confirmed) = oneshot::channel();
            let _ = jobs_in.send(Job { text: held.text.clone(), done: Some(done) }).await;
            let link = self.clone();
            tokio::spawn(async move {
                if matches!(timeout(ACK_WAIT, confirmed).await, Ok(Ok(true))) {
                    (link.on_event)(Event::Delivered);
                } else {
                    // Put it back unless something newer was sent meanwhile.
                    lock(&link.pending).get_or_insert(held);
                }
            });
        }
        drop(jobs_in);

        let result = self.converse(&mut tls, &mut jobs).await;
        self.drop_session(&device, serial);
        let _ = tls.shutdown().await;
        result
    }

    /// Decides whether a new connection is a phone we know, or one being paired.
    async fn admit<S>(&self, stream: &mut S, first: FromPhone) -> io::Result<String>
    where
        S: AsyncWrite + Unpin,
    {
        match first {
            FromPhone::Pair { code, name } => {
                let accepted = {
                    let mut pairing = lock(&self.pairing);
                    let ok = pairing
                        .as_ref()
                        .is_some_and(|p| p.until > Instant::now() && same(&p.code, &code));
                    if ok {
                        *pairing = None; // each code works once
                    }
                    ok
                };
                if accepted {
                    let (id, token) = (secret(9), secret(32));
                    let device =
                        Device { id: id.clone(), name: clean_name(&name), token_hash: hash(&token) };
                    self.store.update(|s| s.devices.push(device))?;
                    let reply = ToPhone::Paired { device: &id, token: &token, pc: &self.pc_name };
                    if let Err(e) = write_frame(stream, &reply).await {
                        // The phone never got its token, so do not keep a ghost entry.
                        let _ = self.store.update(|s| s.devices.retain(|d| d.id != id));
                        return Err(e);
                    }
                    (self.on_event)(Event::Paired);
                    return Ok(id);
                }
            }
            FromPhone::Hello { device, token, name } => {
                let given = hash(&token);
                let known = self
                    .store
                    .get()
                    .devices
                    .iter()
                    .find(|d| d.id == device)
                    .is_some_and(|d| same(&d.token_hash, &given));
                if known {
                    let name = clean_name(&name);
                    let renamed =
                        self.store.get().devices.iter().any(|d| d.id == device && d.name != name);
                    if renamed {
                        self.store.update(|s| {
                            if let Some(d) = s.devices.iter_mut().find(|d| d.id == device) {
                                d.name = name;
                            }
                        })?;
                    }
                    write_frame(stream, &ToPhone::Welcome { pc: &self.pc_name }).await?;
                    return Ok(device);
                }
            }
            _ => {}
        }
        write_frame(stream, &ToPhone::Denied).await?;
        let _ = stream.shutdown().await;
        Err(io::ErrorKind::PermissionDenied.into())
    }

    async fn converse<S>(&self, stream: &mut S, jobs: &mut mpsc::Receiver<Job>) -> io::Result<()>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send,
    {
        let (mut reader, mut writer) = tokio::io::split(stream);
        let mut waiting: HashMap<u64, oneshot::Sender<bool>> = HashMap::new();
        let mut ping = tokio::time::interval(PING_EVERY);
        ping.tick().await;

        // One read stays alive across loop turns, because dropping a half
        // finished read would lose our place in the stream.
        let mut next = Box::pin(read_owned(&mut reader));
        let mut heard = tokio::time::Instant::now();
        loop {
            tokio::select! {
                got = &mut next => {
                    let (message, reader) = got?;
                    heard = tokio::time::Instant::now();
                    if let FromPhone::Ack { id, ok } = message {
                        if let Some(done) = waiting.remove(&id) {
                            let _ = done.send(ok);
                        }
                    }
                    next = Box::pin(read_owned(reader));
                }
                job = jobs.recv() => {
                    // The channel closes when the phone is removed or replaced.
                    let Some(job) = job else { return Ok(()) };
                    let id = self.counter.fetch_add(1, Ordering::Relaxed);
                    if let Some(done) = job.done {
                        waiting.insert(id, done);
                    }
                    let message = ToPhone::Clip { id, text: &job.text };
                    timeout(AUTH_WAIT, write_frame(&mut writer, &message)).await??;
                }
                _ = ping.tick() => {
                    waiting.retain(|_, done| !done.is_closed());
                    timeout(AUTH_WAIT, write_frame(&mut writer, &ToPhone::Ping)).await??;
                }
                _ = tokio::time::sleep_until(heard + SILENCE_LIMIT) => {
                    return Err(io::ErrorKind::TimedOut.into());
                }
            }
        }
    }
}

async fn read_owned<R: AsyncRead + Unpin>(reader: &mut R) -> io::Result<(FromPhone, &mut R)> {
    let message = read_frame(reader, MAX_FRAME_KNOWN).await?;
    Ok((message, reader))
}

/// Every message is a 4 byte big endian length followed by that much JSON.
async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R, max: usize) -> io::Result<FromPhone> {
    let len = reader.read_u32().await? as usize;
    if len > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body).await?;
    Ok(serde_json::from_slice(&body)?)
}

async fn write_frame<W: AsyncWrite + Unpin>(writer: &mut W, message: &ToPhone<'_>) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    let mut frame = Vec::with_capacity(body.len() + 4);
    frame.extend_from_slice(&(body.len() as u32).to_be_bytes());
    frame.extend_from_slice(&body);
    writer.write_all(&frame).await?;
    writer.flush().await
}

/// This PC's addresses, the one used for normal traffic first.
fn local_addresses() -> Vec<IpAddr> {
    let main = std::net::UdpSocket::bind("0.0.0.0:0").and_then(|s| {
        s.connect("192.0.2.1:9")?; // picks a route, sends nothing
        Ok(s.local_addr()?.ip())
    });
    let mut all: Vec<IpAddr> = main.into_iter().filter(|a| !a.is_unspecified()).collect();
    let virtual_card = |name: &str| {
        let name = name.to_lowercase();
        ["vethernet", "virtualbox", "vmware", "wsl", "docker"].iter().any(|v| name.contains(v))
    };
    for card in if_addrs::get_if_addrs().unwrap_or_default() {
        let ip = card.ip();
        if let IpAddr::V4(v4) = ip {
            let usable = !v4.is_loopback() && !v4.is_link_local() && !virtual_card(&card.name);
            if usable && !all.contains(&ip) {
                all.push(ip);
            }
        }
    }
    all.truncate(5);
    all
}

#[cfg(test)]
#[path = "link_tests.rs"]
mod tests;
