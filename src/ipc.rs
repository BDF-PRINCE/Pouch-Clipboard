//! Line-delimited JSON between the windows and the daemon: over a private
//! unix socket on Linux, over a localhost TCP port guarded by a random token
//! (kept in the user's temp folder) on Windows.

use std::io::{BufRead, BufReader, Read, Write};
#[cfg(windows)]
use std::net::{TcpListener, TcpStream as Stream};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream as Stream};
#[cfg(unix)]
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::paths;

/// Largest request accepted: a 200 MB image (the biggest Pouch keeps) in base64
/// plus room for the JSON around it.
const MAX_REQUEST: u64 = 300 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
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
    CopyEntry {
        id: String,
        paste: bool,
    },
    /// Put raw content on the clipboard.
    CopyRaw {
        mime: String,
        /// base64
        data: String,
        /// Content from the secret vault: never recorded in the history,
        /// auto-cleared, and (if enabled) hidden from other clipboard managers.
        secret: bool,
        /// Also add it to Pouch's own history (ignored when `secret`).
        add_to_history: bool,
        paste: bool,
    },
    /// Clear the clipboard if it currently holds content with this hash.
    ClearIfHash {
        hash: String,
    },
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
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
    let stream = connect().map_err(|e| e.to_string())?;
    #[cfg(windows)]
    let token = read_endpoint().ok_or("not running")?.1;
    #[cfg(not(windows))]
    let token = String::new();
    exchange(stream, &token, req)
}

fn exchange(mut stream: Stream, token: &str, req: &Request) -> Result<Response, String> {
    stream.set_read_timeout(Some(TIMEOUT)).ok();
    let mut line = String::new();
    if cfg!(windows) {
        line.push_str(token);
        line.push('\n');
    }
    line.push_str(&serde_json::to_string(req).map_err(|e| e.to_string())?);
    line.push('\n');
    stream.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
    let mut resp = String::new();
    BufReader::new(stream).take(64 * 1024).read_line(&mut resp).map_err(|e| e.to_string())?;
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
    let (port, _) =
        read_endpoint().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "not running"))?;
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

/// An accepted client whose request hasn't been read yet.
pub struct Conn {
    stream: Stream,
    #[cfg(windows)]
    token: String,
}

impl Server {
    #[cfg(unix)]
    pub fn bind() -> std::io::Result<Self> {
        Self::bind_at(&paths::socket_path())
    }

    #[cfg(unix)]
    pub fn bind_at(sock: &Path) -> std::io::Result<Self> {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::remove_file(sock);
        let listener = UnixListener::bind(sock)?;
        // The runtime folder is already 0700; this is belt and braces.
        std::fs::set_permissions(sock, std::fs::Permissions::from_mode(0o600))?;
        Ok(Self { listener })
    }

    #[cfg(windows)]
    pub fn bind() -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let mut raw = [0u8; 24];
        getrandom::fill(&mut raw).map_err(|e| std::io::Error::other(e.to_string()))?;
        let token = crate::util::hex(&raw);
        crate::util::atomic_write(&paths::socket_path(), format!("{port} {token}").as_bytes())?;
        Ok(Self { listener, token })
    }

    /// Wait for the next client. Reading its request is left to
    /// [`Conn::read_request`], so a slow client never holds up the others.
    pub fn accept(&self) -> std::io::Result<Conn> {
        let (stream, _) = self.listener.accept()?;
        Ok(Conn {
            stream,
            #[cfg(windows)]
            token: self.token.clone(),
        })
    }
}

impl Conn {
    /// Read the client's request. `None` if it hung up, timed out or (on
    /// Windows) didn't know the token: such a client gets no reply.
    pub fn read_request(&mut self) -> Option<Result<Request, String>> {
        self.stream.set_read_timeout(Some(TIMEOUT)).ok();
        let mut reader = BufReader::new(self.stream.try_clone().ok()?);
        #[cfg(windows)]
        {
            let mut token = String::new();
            (&mut reader).take(256).read_line(&mut token).ok()?;
            if !constant_time_eq(token.trim().as_bytes(), self.token.as_bytes()) {
                return None;
            }
        }
        let mut line = String::new();
        let n = (&mut reader).take(MAX_REQUEST).read_line(&mut line).ok()?;
        if n == 0 {
            return None;
        }
        if !line.ends_with('\n') && n as u64 >= MAX_REQUEST {
            return Some(Err("request too large".into()));
        }
        Some(serde_json::from_str::<Request>(&line).map_err(|e| format!("bad request: {e}")))
    }

    pub fn reply(mut self, resp: &Response) {
        let mut out = serde_json::to_string(resp).unwrap_or_else(|_| "{\"ok\":false}".into());
        out.push('\n');
        let _ = self.stream.write_all(out.as_bytes());
    }
}

#[cfg(windows)]
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::util::testing::TempDir;

    #[test]
    fn requests_have_a_stable_wire_format() {
        let req = Request::CopyEntry { id: "abc".into(), paste: true };
        let json = serde_json::to_string(&req).unwrap();
        assert_eq!(json, r#"{"cmd":"copy_entry","id":"abc","paste":true}"#);
        assert_eq!(serde_json::from_str::<Request>(&json).unwrap(), req);
        assert_eq!(serde_json::from_str::<Request>(r#"{"cmd":"ping"}"#).unwrap(), Request::Ping);
        let resp: Response = serde_json::from_str(r#"{"ok":true}"#).unwrap();
        assert_eq!(resp, Response::ok());
    }

    #[test]
    fn round_trip_over_a_socket() {
        let dir = TempDir::new("ipc");
        let sock = dir.path().join("s.sock");
        let server = Server::bind_at(&sock).unwrap();
        let client = std::thread::spawn({
            let sock = sock.clone();
            move || {
                let req = Request::ClearIfHash { hash: "h".into() };
                exchange(Stream::connect(&sock).unwrap(), "", &req)
            }
        });
        let mut conn = server.accept().unwrap();
        let req = conn.read_request().unwrap().unwrap();
        assert_eq!(req, Request::ClearIfHash { hash: "h".into() });
        conn.reply(&Response::err("nope"));
        assert_eq!(client.join().unwrap().unwrap(), Response::err("nope"));
    }

    #[test]
    fn malformed_requests_get_an_error_and_hangups_get_nothing() {
        let dir = TempDir::new("ipc-bad");
        let sock = dir.path().join("s.sock");
        let server = Server::bind_at(&sock).unwrap();

        let mut s = Stream::connect(&sock).unwrap();
        s.write_all(b"{\"cmd\":\"launch_missiles\"}\n").unwrap();
        let mut conn = server.accept().unwrap();
        assert!(conn.read_request().unwrap().unwrap_err().starts_with("bad request"));

        drop(Stream::connect(&sock).unwrap());
        let mut conn = server.accept().unwrap();
        assert!(conn.read_request().is_none());
    }
}
