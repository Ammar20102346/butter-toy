//! Single-instance control socket (Unix domain socket in $XDG_RUNTIME_DIR).
//!
//! The server is polled from the same Wayland event loop — no listener thread.
//! Line-based plain text commands keep the protocol debuggable with socat/nc.

use std::fs;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::physics::{Mode, Skin};

pub const MAX_COMMAND_BYTES: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkinArg {
    Set(Skin),
    Next,
    Prev,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MuteArg {
    On,
    Off,
    Toggle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Toggle,
    Summon,
    Hide,
    Quit,
    Status,
    Skin(SkinArg),
    Mute(MuteArg),
    Mode(Mode),
}

impl Command {
    pub fn parse(line: &str) -> Result<Self, String> {
        let mut parts = line.split_whitespace();
        let Some(head) = parts.next() else {
            return Err("empty command".into());
        };
        let arg = parts.next();
        if parts.next().is_some() {
            return Err("too many arguments".into());
        }
        match (head, arg) {
            ("toggle", None) => Ok(Self::Toggle),
            ("summon" | "wake", None) => Ok(Self::Summon),
            ("hide" | "rest" | "dismiss", None) => Ok(Self::Hide),
            ("quit" | "exit", None) => Ok(Self::Quit),
            ("status", None) => Ok(Self::Status),
            ("skin", Some(a)) => match a.to_ascii_lowercase().as_str() {
                "next" => Ok(Self::Skin(SkinArg::Next)),
                "prev" | "previous" => Ok(Self::Skin(SkinArg::Prev)),
                other => Skin::parse(other)
                    .map(|s| Self::Skin(SkinArg::Set(s)))
                    .ok_or_else(|| format!("unknown skin {other:?}")),
            },
            ("mute", Some(a)) => match a.to_ascii_lowercase().as_str() {
                "on" | "true" | "1" => Ok(Self::Mute(MuteArg::On)),
                "off" | "false" | "0" => Ok(Self::Mute(MuteArg::Off)),
                "toggle" => Ok(Self::Mute(MuteArg::Toggle)),
                other => Err(format!("unknown mute value {other:?}")),
            },
            ("mode", Some(a)) => Mode::parse(a)
                .map(Self::Mode)
                .ok_or_else(|| format!("unknown mode {a:?}")),
            _ => Err(format!("unknown command {head:?}")),
        }
    }
}

pub struct Request {
    pub command: Result<Command, String>,
    stream: UnixStream,
}

impl Request {
    pub fn reply(mut self, message: &str) {
        let _ = self.stream.set_write_timeout(Some(Duration::from_millis(80)));
        let _ = self.stream.write_all(message.as_bytes());
        if !message.ends_with('\n') {
            let _ = self.stream.write_all(b"\n");
        }
    }
}

pub struct IpcServer {
    listener: UnixListener,
    path: PathBuf,
}

impl IpcServer {
    /// Bind the control socket. Removes a stale socket if nobody is listening;
    /// returns `AlreadyExists` if another butter-toy instance is alive.
    pub fn bind(path: &Path) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = fs::create_dir_all(parent);
            }
        }
        let listener = match UnixListener::bind(path) {
            Ok(l) => l,
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
                if UnixStream::connect(path).is_ok() {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "another butter-toy instance is already running",
                    ));
                }
                let _ = fs::remove_file(path);
                UnixListener::bind(path)?
            }
            Err(e) => return Err(e),
        };
        listener.set_nonblocking(true)?;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        Ok(Self { listener, path: path.to_path_buf() })
    }

    pub fn raw_fd(&self) -> RawFd {
        self.listener.as_raw_fd()
    }

    /// Accept all currently pending connections and read one command line from
    /// each. Never blocks longer than a few milliseconds per client.
    pub fn accept_requests(&self) -> Vec<Request> {
        let mut out = Vec::new();
        loop {
            match self.listener.accept() {
                Ok((mut stream, _addr)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(60)));
                    let line = read_line(&mut stream);
                    match line {
                        Ok(text) if !text.is_empty() => {
                            out.push(Request { command: Command::parse(&text), stream });
                        }
                        _ => {}
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        out
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn read_line(stream: &mut UnixStream) -> io::Result<String> {
    let mut buf = Vec::with_capacity(64);
    let mut chunk = [0u8; 128];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.contains(&b'\n') || buf.len() >= MAX_COMMAND_BYTES {
                    break;
                }
            }
            Err(e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut =>
            {
                break
            }
            Err(e) => return Err(e),
        }
    }
    if buf.len() > MAX_COMMAND_BYTES {
        buf.truncate(MAX_COMMAND_BYTES);
    }
    let text = String::from_utf8_lossy(&buf);
    Ok(text.lines().next().unwrap_or("").trim().to_string())
}

/// Send a command to a running instance and return its reply (if any).
pub fn send_command(path: &Path, command: &str) -> io::Result<String> {
    let mut stream = UnixStream::connect(path)?;
    stream.set_write_timeout(Some(Duration::from_millis(300)))?;
    stream.set_read_timeout(Some(Duration::from_millis(500)))?;
    stream.write_all(command.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut reply = String::new();
    let _ = stream.read_to_string(&mut reply);
    Ok(reply.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    fn temp_socket(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "bt-{name}-{}-{}.sock",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn parses_commands() {
        assert_eq!(Command::parse("toggle"), Ok(Command::Toggle));
        assert_eq!(Command::parse("skin melty"), Ok(Command::Skin(SkinArg::Set(Skin::Melty))));
        assert_eq!(Command::parse("skin next"), Ok(Command::Skin(SkinArg::Next)));
        assert_eq!(Command::parse("mute toggle"), Ok(Command::Mute(MuteArg::Toggle)));
        assert_eq!(Command::parse("mode persistent"), Ok(Command::Mode(Mode::Persistent)));
        assert_eq!(Command::parse("hide"), Ok(Command::Hide));
        assert_eq!(Command::parse("status"), Ok(Command::Status));
        assert!(Command::parse("").is_err());
        assert!(Command::parse("skin banana").is_err());
        assert!(Command::parse("mode fast").is_err());
        assert!(Command::parse("toggle extra").is_err());
    }

    #[test]
    fn socket_roundtrip_and_cleanup() {
        let path = temp_socket("rt");
        let server = IpcServer::bind(&path).unwrap();
        let p = path.clone();
        let client = thread::spawn(move || send_command(&p, "status").unwrap());
        // Accept on a short loop; the client is connecting concurrently.
        let mut handled = false;
        for _ in 0..200 {
            for req in server.accept_requests() {
                assert_eq!(req.command, Ok(Command::Status));
                req.reply("ok mode=on-demand");
                handled = true;
            }
            if handled {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert!(handled, "server never accepted the client");
        assert_eq!(client.join().unwrap(), "ok mode=on-demand");
        let drop_path = path.clone();
        drop(server);
        assert!(!drop_path.exists(), "socket must be removed on drop");
    }

    #[test]
    fn second_instance_and_stale_socket() {
        let path = temp_socket("stale");
        fs::write(&path, b"not a socket").unwrap();
        let server = IpcServer::bind(&path).unwrap();
        let err = IpcServer::bind(&path).err().expect("second bind must fail");
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        drop(server);

        // A dead socket file is cleaned up and rebound.
        fs::write(&path, b"leftover").unwrap();
        let server2 = IpcServer::bind(&path).unwrap();
        drop(server2);
        assert!(!path.exists());
    }
}
