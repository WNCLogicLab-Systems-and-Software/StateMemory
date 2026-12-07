use crate::ipc::{
    ensure_secure_socket_parent, peer_credentials, remove_stale_socket, IpcSecurityError,
};
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
#[cfg(unix)]
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[derive(Debug)]
pub enum ControlServerError {
    Io(std::io::Error),
    Ipc(IpcSecurityError),
    Invalid(&'static str),
}

impl From<std::io::Error> for ControlServerError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<IpcSecurityError> for ControlServerError {
    fn from(err: IpcSecurityError) -> Self {
        Self::Ipc(err)
    }
}

impl std::fmt::Display for ControlServerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "io: {e}"),
            Self::Ipc(e) => write!(f, "ipc: {e}"),
            Self::Invalid(s) => write!(f, "invalid: {s}"),
        }
    }
}

impl std::error::Error for ControlServerError {}

pub struct ControlServer {
    socket_path: PathBuf,
    paused: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl ControlServer {
    pub fn new(socket_path: PathBuf, paused: Arc<AtomicBool>) -> Self {
        Self {
            socket_path,
            paused,
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
        }
    }

    pub fn start(&mut self) -> Result<(), ControlServerError> {
        if self.thread.is_some() {
            return Ok(());
        }

        ensure_secure_socket_parent(&self.socket_path)?;
        remove_stale_socket(&self.socket_path)?;

        let listener = UnixListener::bind(&self.socket_path)?;
        fs::set_permissions(&self.socket_path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;

        let paused = Arc::clone(&self.paused);
        let stop = Arc::clone(&self.stop);
        stop.store(false, Ordering::Release);

        self.thread = Some(thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                while !stop.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            if let Ok(creds) = peer_credentials(&stream) {
                                #[cfg(unix)]
                                let current_uid = unsafe { libc::getuid() };
                                #[cfg(not(unix))]
                                let current_uid = 1000;
                                if creds.uid == current_uid {
                                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                                    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                                    handle_control_client(&mut stream, &paused);
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }
                if !stop.load(Ordering::Acquire) {
                    poll_listener(&listener, 100);
                }
            }
        }));

        Ok(())
    }

    pub fn close(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = fs::remove_file(&self.socket_path);
    }
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        self.close();
    }
}

fn handle_control_client(stream: &mut UnixStream, paused: &AtomicBool) {
    use std::io::Read;
    let mut reader = BufReader::new(stream.try_clone().unwrap()).take(4096);
    let mut line = String::new();
    if reader.read_line(&mut line).is_ok() {
        let req: Value = serde_json::from_str(line.trim()).unwrap_or(json!({}));
        let action = req.get("action").and_then(Value::as_str).unwrap_or("");
        let response = match action {
            "pause" => {
                paused.store(true, Ordering::Release);
                json!({
                    "status": "ok",
                    "action": "pause",
                    "paused": true,
                    "pid": std::process::id(),
                })
            }
            "resume" => {
                paused.store(false, Ordering::Release);
                json!({
                    "status": "ok",
                    "action": "resume",
                    "paused": false,
                    "pid": std::process::id(),
                })
            }
            "status" => {
                json!({
                    "status": "ok",
                    "action": "status",
                    "paused": paused.load(Ordering::Acquire),
                    "pid": std::process::id(),
                })
            }
            other => {
                json!({
                    "status": "error",
                    "error": format!("unknown action '{other}'"),
                })
            }
        };

        let mut resp_bytes = serde_json::to_vec(&response).unwrap_or_default();
        resp_bytes.push(b'\n');
        let _ = stream.write_all(&resp_bytes);
        let _ = stream.flush();
    }
}

fn poll_listener(listener: &UnixListener, timeout_ms: i32) -> bool {
    #[cfg(unix)]
    {
        let mut pfd = libc::pollfd {
            fd: listener.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let rc = unsafe { libc::poll(&mut pfd as *mut libc::pollfd, 1, timeout_ms.max(0)) };
        rc > 0 && (pfd.revents & libc::POLLIN) != 0
    }
    #[cfg(not(unix))]
    {
        thread::sleep(Duration::from_millis(timeout_ms.max(0) as u64));
        false
    }
}

pub fn send_control_command(socket_path: &Path, action: &str) -> Result<Value, String> {
    if !socket_path.exists() {
        return Err(format!(
            "control socket '{}' does not exist; is resident daemon running?",
            socket_path.display()
        ));
    }
    let mut stream = UnixStream::connect(socket_path)
        .map_err(|e| format!("failed to connect to control socket: {e}"))?;

    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .map_err(|e| format!("failed to set timeout: {e}"))?;
    stream
        .set_write_timeout(Some(Duration::from_secs(3)))
        .map_err(|e| format!("failed to set timeout: {e}"))?;

    let req = json!({"action": action});
    let mut req_bytes = serde_json::to_vec(&req).map_err(|e| e.to_string())?;
    req_bytes.push(b'\n');

    stream
        .write_all(&req_bytes)
        .map_err(|e| format!("failed to send control request: {e}"))?;
    stream.flush().map_err(|e| format!("flush failed: {e}"))?;

    use std::io::Read;
    let mut reader = BufReader::new(stream).take(4096);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|e| format!("failed to read control response: {e}"))?;

    serde_json::from_str(line.trim()).map_err(|e| format!("invalid control JSON response: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn control_server_lifecycle_and_actions() {
        let dir = tempdir().unwrap();
        let sock_path = dir.path().join("control.sock");
        let paused = Arc::new(AtomicBool::new(false));

        let mut server = ControlServer::new(sock_path.clone(), Arc::clone(&paused));
        server.start().unwrap();

        // 1. Initial status
        let status = send_control_command(&sock_path, "status").unwrap();
        assert_eq!(status["status"], "ok");
        assert_eq!(status["paused"], false);

        // 2. Pause
        let pause_res = send_control_command(&sock_path, "pause").unwrap();
        assert_eq!(pause_res["status"], "ok");
        assert_eq!(pause_res["paused"], true);
        assert!(paused.load(Ordering::Acquire));

        // 3. Status reflects paused
        let status2 = send_control_command(&sock_path, "status").unwrap();
        assert_eq!(status2["paused"], true);

        // 4. Resume
        let resume_res = send_control_command(&sock_path, "resume").unwrap();
        assert_eq!(resume_res["status"], "ok");
        assert_eq!(resume_res["paused"], false);
        assert!(!paused.load(Ordering::Acquire));

        server.close();
        assert!(!sock_path.exists());
    }
}
