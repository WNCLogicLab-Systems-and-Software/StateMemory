use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 65536; // per stream
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoundedCommandStatus {
    Success,
    Timeout,
    OutputLimit,
    NonzeroExit,
    SignaledExit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandSpawnFailure {
    Unavailable,
    PermissionDenied,
    Other,
}

/// Classifies an execution error without exposing its uncontrolled message or path.
pub fn classify_spawn_error(error: &io::Error) -> CommandSpawnFailure {
    match error.kind() {
        io::ErrorKind::NotFound => CommandSpawnFailure::Unavailable,
        io::ErrorKind::PermissionDenied => CommandSpawnFailure::PermissionDenied,
        _ => CommandSpawnFailure::Other,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundedCommandResult {
    pub success: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub overflow: bool,
}

impl BoundedCommandResult {
    /// Output-limit observation takes precedence over timeout. Captured output
    /// remains private transport data; callers must validate it before evidence use.
    pub fn status(&self) -> BoundedCommandStatus {
        if self.overflow {
            BoundedCommandStatus::OutputLimit
        } else if self.timed_out {
            BoundedCommandStatus::Timeout
        } else if self.success {
            BoundedCommandStatus::Success
        } else if self.exit_code.is_some() {
            BoundedCommandStatus::NonzeroExit
        } else {
            BoundedCommandStatus::SignaledExit
        }
    }
}

#[cfg(target_os = "linux")]
use std::os::{fd::AsRawFd, unix::process::CommandExt};

#[cfg(target_os = "linux")]
fn kill_and_reap(child: &mut std::process::Child) -> io::Result<std::process::ExitStatus> {
    // The leader has not been reaped: its PID (also PGID) cannot have been reused.
    unsafe {
        libc::killpg(child.id() as i32, libc::SIGKILL);
    }
    // Also address the direct child if it changed process groups itself.
    let _ = child.kill();
    child.wait()
}

#[cfg(target_os = "linux")]
fn exited_without_reaping(child: &std::process::Child) -> io::Result<bool> {
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let result = unsafe {
        libc::waitid(
            libc::P_PID,
            child.id(),
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    if result == -1 {
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::Interrupted {
            return Ok(false);
        }
        return Err(error);
    }
    Ok(unsafe { info.si_pid() } != 0)
}

#[cfg(target_os = "linux")]
fn nonblocking(fd: i32) -> io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags == -1 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn read_once<R: Read>(pipe: &mut Option<R>, bytes: &mut Vec<u8>, cap: usize) -> io::Result<()> {
    let Some(reader) = pipe.as_mut() else {
        return Ok(());
    };
    let mut buffer = [0u8; 4096];
    let available = buffer.len().min(cap - bytes.len());
    match reader.read(&mut buffer[..available]) {
        Ok(0) => *pipe = None,
        Ok(size) => bytes.extend_from_slice(&buffer[..size]),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
            ) => {}
        Err(error) => return Err(error),
    }
    Ok(())
}

// Lossy decoding retains the existing interface, but expansion of malformed UTF-8
// cannot make the returned String exceed the caller's byte budget.
fn capture_text(bytes: &[u8], cap: usize) -> String {
    let mut text = String::with_capacity(bytes.len().min(cap));
    let mut remaining = bytes;
    while !remaining.is_empty() {
        let (valid, invalid) = match std::str::from_utf8(remaining) {
            Ok(_) => (remaining.len(), None),
            Err(error) => (error.valid_up_to(), Some(error.error_len())),
        };
        let prefix = std::str::from_utf8(&remaining[..valid]).expect("validated UTF-8 prefix");
        let mut length = prefix.len().min(cap - text.len());
        while !prefix.is_char_boundary(length) {
            length -= 1;
        }
        text.push_str(&prefix[..length]);
        if length < valid {
            break;
        }
        remaining = &remaining[valid..];
        let Some(invalid) = invalid else { break };
        if text.len() + '\u{fffd}'.len_utf8() > cap {
            // Preserve a detectable invalid-byte marker rather than returning
            // an apparently valid version prefix after silently dropping it.
            if cap >= '\u{fffd}'.len_utf8() {
                let mut length = cap - '\u{fffd}'.len_utf8();
                while !text.is_char_boundary(length) {
                    length -= 1;
                }
                text.truncate(length);
                text.push('\u{fffd}');
            }
            break;
        }
        text.push('\u{fffd}');
        match invalid {
            Some(length) => remaining = &remaining[length..],
            None => break,
        }
    }
    let trimmed = text.trim();
    let start = text.len() - text.trim_start().len();
    let length = trimmed.len();
    text.drain(..start);
    text.truncate(length);
    text
}

/// Runs with closed stdin, per-stream capture limits and a deadline that includes
/// inherited pipe handles. Linux nonblocking polling creates no reader threads.
/// Kills the child's process group and reaps the direct child before returning,
/// including after ordinary completion so closed-pipe descendants do not linger. A descendant may escape with setsid; its
/// pipe handles are closed at the deadline, but escaped-process containment is
/// not claimed. This helper is not a subprocess filesystem sandbox.
#[cfg(target_os = "linux")]
pub fn run_bounded(
    mut command: Command,
    timeout: Duration,
    max_bytes: usize,
) -> Result<BoundedCommandResult, io::Error> {
    let capture_cap = max_bytes
        .checked_add(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid output limit"))?;
    let start = Instant::now();
    command.process_group(0);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let mut raw_stdout = Vec::new();
    let mut raw_stderr = Vec::new();
    // Cap each backing allocation as well as the number of bytes retained.
    raw_stdout.try_reserve_exact(capture_cap).map_err(|_| {
        let _ = kill_and_reap(&mut child);
        io::Error::other("output allocation failed")
    })?;
    raw_stderr.try_reserve_exact(capture_cap).map_err(|_| {
        let _ = kill_and_reap(&mut child);
        io::Error::other("output allocation failed")
    })?;
    let execution = (|| -> io::Result<(bool, bool)> {
        nonblocking(stdout.as_ref().expect("piped stdout").as_raw_fd())?;
        nonblocking(stderr.as_ref().expect("piped stderr").as_raw_fd())?;
        loop {
            // One bounded read per stream keeps stderr and the deadline fair
            // even when stdout produces data continuously.
            read_once(&mut stdout, &mut raw_stdout, capture_cap)?;
            read_once(&mut stderr, &mut raw_stderr, capture_cap)?;
            if raw_stdout.len() > max_bytes || raw_stderr.len() > max_bytes {
                return Ok((false, true));
            }
            if start.elapsed() >= timeout {
                return Ok((true, false));
            }
            if exited_without_reaping(&child)? && stdout.is_none() && stderr.is_none() {
                return Ok((false, false));
            }
            let mut descriptors = [
                libc::pollfd {
                    fd: stdout.as_ref().map_or(-1, AsRawFd::as_raw_fd),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: stderr.as_ref().map_or(-1, AsRawFd::as_raw_fd),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            let remaining = timeout.saturating_sub(start.elapsed());
            let wait_ms = remaining.as_millis().clamp(1, 10) as i32;
            if unsafe { libc::poll(descriptors.as_mut_ptr(), 2, wait_ms) } == -1 {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
        }
    })();
    // Close inherited handles before cleanup. No reader can outlive this call.
    drop(stdout);
    drop(stderr);
    let (timed_out, overflow) = match execution {
        Ok(state) => state,
        Err(error) => {
            let _ = kill_and_reap(&mut child);
            return Err(error);
        }
    };
    // Even a completed probe can leave same-group descendants with closed
    // output pipes. Terminate that group while the unreaped leader still pins
    // its PGID, then reap the leader and preserve its actual exit status.
    let status = kill_and_reap(&mut child)?;
    Ok(BoundedCommandResult {
        success: !timed_out && !overflow && status.success(),
        exit_code: status.code(),
        stdout: capture_text(&raw_stdout[..raw_stdout.len().min(max_bytes)], max_bytes),
        stderr: capture_text(&raw_stderr[..raw_stderr.len().min(max_bytes)], max_bytes),
        timed_out,
        overflow,
    })
}

#[cfg(not(target_os = "linux"))]
pub fn run_bounded(
    _command: Command,
    _timeout: Duration,
    _max_bytes: usize,
) -> Result<BoundedCommandResult, io::Error> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "bounded process execution requires Linux",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_text_bounds_lossy_utf8_and_trims() {
        assert_eq!(capture_text(b"  hello \n", 16), "hello");
        assert_eq!(capture_text(&[0xff, 0xff, 0xff], 4), "\u{fffd}");
        assert_eq!(capture_text("\u{03b1}\u{03b2}".as_bytes(), 3), "\u{03b1}");
    }
    #[test]
    fn run_bounded_captures_stdout() {
        let mut cmd = Command::new("echo");
        cmd.arg("hello world");
        let res = run_bounded(cmd, Duration::from_secs(2), 1024).unwrap();
        assert!(res.success);
        assert_eq!(res.stdout, "hello world");
        assert_eq!(res.exit_code, Some(0));
        assert!(!res.timed_out);
        assert!(!res.overflow);
    }

    #[test]
    fn run_bounded_handles_timeout() {
        let mut cmd = Command::new("sleep");
        cmd.arg("10");
        let res = run_bounded(cmd, Duration::from_millis(50), 1024).unwrap();
        assert!(!res.success);
        assert!(res.timed_out);
    }

    #[test]
    fn run_bounded_detects_overflow() {
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg("yes | head -n 100");
        let res = run_bounded(cmd, Duration::from_secs(2), 16).unwrap();
        assert!(!res.success);
        assert!(res.overflow);
        assert!(res.stdout.len() <= 16);
    }

    #[test]
    fn run_bounded_descendant_pipe_retention_does_not_hang() {
        let mut cmd = Command::new("sh");
        // Spawns background sleep inheriting stdout/stderr while parent exits immediately
        cmd.arg("-c").arg("(sleep 5 >&1) & exit 0");
        let start = Instant::now();
        let res = run_bounded(cmd, Duration::from_millis(150), 1024).unwrap();
        let elapsed = start.elapsed();

        assert!(
            elapsed < Duration::from_secs(2),
            "Command should terminate promptly at deadline instead of blocking on descendant pipe (elapsed: {elapsed:?})"
        );
        assert!(res.timed_out, "Command should be marked timed_out");
    }
}
