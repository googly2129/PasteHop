//! Settings, paired phones and this PC's certificate, kept in one JSON file
//! in the user's own config folder. Clipboard text is never written here.

use std::{
    fs, io,
    path::PathBuf,
    sync::{Mutex, MutexGuard},
};

use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};

pub const DEFAULT_HOTKEY: &str = "Ctrl+Alt+P";

#[derive(Clone, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// SHA-256 of the phone's token. The token itself lives only on the phone.
    pub token_hash: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub cert: String,
    pub key: String,
    pub devices: Vec<Device>,
    pub hotkey: String,
    pub widget_visible: bool,
    pub widget_pos: Option<(i32, i32)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            cert: String::new(),
            key: String::new(),
            devices: Vec::new(),
            hotkey: DEFAULT_HOTKEY.into(),
            widget_visible: true,
            widget_pos: None,
        }
    }
}

pub struct Store {
    path: PathBuf,
    state: Mutex<State>,
}

impl Store {
    pub fn open(path: PathBuf) -> io::Result<Self> {
        let mut state = match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(state) => state,
                Err(_) => {
                    // Keep the damaged file for inspection and start clean.
                    let _ = fs::rename(&path, path.with_extension("damaged.json"));
                    State::default()
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => State::default(),
            Err(e) => return Err(e),
        };
        let fresh = state.cert.is_empty() || state.key.is_empty();
        if fresh {
            let made = rcgen::generate_simple_self_signed(vec!["pastehop".to_string()])
                .map_err(io::Error::other)?;
            state.cert = STANDARD.encode(made.cert.der());
            state.key = STANDARD.encode(made.signing_key.serialize_der());
            // Phones pin the certificate, so old pairings cannot work with a new one.
            state.devices.clear();
        }
        let store = Self { path, state: Mutex::new(state) };
        if fresh {
            store.save(&store.get())?;
        }
        Ok(store)
    }

    pub fn get(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn update(&self, change: impl FnOnce(&mut State)) -> io::Result<()> {
        let mut state = self.get();
        change(&mut state);
        self.save(&state)
    }

    pub fn identity(&self) -> (Vec<u8>, Vec<u8>) {
        let s = self.get();
        (
            STANDARD.decode(&s.cert).unwrap_or_default(),
            STANDARD.decode(&s.key).unwrap_or_default(),
        )
    }

    fn save(&self, state: &State) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(state)?)?;
        fs::rename(&tmp, &self.path)
    }
}
