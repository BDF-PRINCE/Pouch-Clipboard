//! Line-delimited JSON over a private unix socket between the windows and the daemon.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::paths;

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Ping,
    Toggle,
    Show,
    Hide,
    OpenSettings,
    /// Settings changed on disk: reapply keybind, window rules, blur.
    Reload,
    Quit,
    /// Put a history entry on the clipboard (and move it to the top).
    CopyEntry { id: String, paste: bool },
    /// Put raw content on the clipboard.
    CopyRaw {
        mime: String,
        /// base64
        data: String,
        /// Mark as sensitive: hidden from clipboard managers, auto-cleared.
        secret: bool,
        /// Also add it to Pouch's own history.
        add_to_history: bool,
        paste: bool,
    },
    /// Clear the clipboard if it currently holds content with this hash.
    ClearIfHash { hash: String },
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Response {
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
}

impl Response {
    pub fn ok() -> Self {
        Self { ok: true, error: None }
    }
    pub fn err(e: impl Into<String>) -> Self {
        Self { ok: false, error: Some(e.into()) }
    }
}

pub fn send(req: &Request) -> Result<Response, String> {
    let mut stream = UnixStream::connect(paths::socket_path()).map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(Duration::from_secs(10))).ok();
    let mut line = serde_json::to_string(req).map_err(|e| e.to_string())?;
    line.push('\n');
    stream.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream);
    let mut resp = String::new();
    reader.read_line(&mut resp).map_err(|e| e.to_string())?;
    serde_json::from_str(&resp).map_err(|e| e.to_string())
}

pub fn daemon_running() -> bool {
    matches!(send(&Request::Ping), Ok(r) if r.ok)
}
