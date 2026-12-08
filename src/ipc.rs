//! Line-delimited JSON between the windows and the daemon: over a private
//! unix socket on Linux, over a localhost TCP port guarded by a random token
//! (kept in the user's temp folder) on Windows.

use std::io::{BufRead, BufReader, Write};
#[cfg(windows)]
use std::net::{TcpListener, TcpStream as Stream};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream as Stream};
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
    let mut stream = connect().map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(Duration::from_secs(10))).ok();
    let mut line = String::new();
    #[cfg(windows)]
    {
        line.push_str(&read_endpoint().ok_or("not running")?.1);
        line.push('\n');
    }
    line.push_str(&serde_json::to_string(req).map_err(|e| e.to_string())?);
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

#[cfg(unix)]
fn connect() -> std::io::Result<Stream> {
    Stream::connect(paths::socket_path())
}

#[cfg(windows)]
fn read_endpoint() -> Option<(u16, String)> {
    let text = std::fs::read_to_string(paths::socket_path()).ok()?;
    let mut parts = text.split_whitespace();
    Some((parts.next()?.parse().ok()?, parts.next()?.to_string()))
}

#[cfg(windows)]
fn connect() -> std::io::Result<Stream> {
    let (port, _) = read_endpoint()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "not running"))?;
    Stream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(2))
}

/// The daemon's end.
pub struct Server {
    #[cfg(unix)]
    listener: UnixListener,
    #[cfg(windows)]
    listener: TcpListener,
    #[cfg(windows)]
    token: String,
}

impl Server {
    #[cfg(unix)]
    pub fn bind() -> std::io::Result<Self> {
        use std::os::unix::fs::PermissionsExt;
        let sock = paths::socket_path();
        let _ = std::fs::remove_file(&sock);
        let listener = UnixListener::bind(&sock)?;
        let _ = std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o600));
        Ok(Self { listener })
    }

    #[cfg(windows)]
    pub fn bind() -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let mut raw = [0u8; 24];
        let _ = getrandom::fill(&mut raw);
        let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        crate::util::atomic_write(&paths::socket_path(), format!("{port} {token}").as_bytes())?;
        Ok(Self { listener, token })
    }

    /// Wait for the next client and read its request.
    pub fn accept(&self) -> Option<(Stream, Result<Request, String>)> {
        let (stream, _) = self.listener.accept().ok()?;
        stream.set_read_timeout(Some(Duration::from_secs(10))).ok();
        let mut reader = BufReader::new(stream.try_clone().ok()?);
        #[cfg(windows)]
        {
            let mut token = String::new();
            reader.read_line(&mut token).ok()?;
            if !constant_time_eq(token.trim().as_bytes(), self.token.as_bytes()) {
                return None;
            }
        }
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let req = serde_json::from_str::<Request>(&line).map_err(|e| format!("bad request: {e}"));
        Some((stream, req))
    }
}

#[cfg(windows)]
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn reply(mut stream: Stream, resp: &Response) {
    let mut out = serde_json::to_string(resp).unwrap_or_else(|_| "{\"ok\":false}".into());
    out.push('\n');
    let _ = stream.write_all(out.as_bytes());
}
