use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 65536; // 64 KB
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundedCommandResult {
    pub success: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub overflow: bool,
}

#[cfg(unix)]
use std::os::unix::process::CommandExt;

fn kill_child_and_group(pid: i32, child: &mut std::process::Child) {
    #[cfg(unix)]
    unsafe {
        let _ = libc::killpg(pid, libc::SIGKILL);
        let _ = libc::kill(-pid, libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Runs a command with a strict timeout and output size limit.
/// Output is capped at `max_bytes` on both stdout and stderr.
/// Child processes and all descendants in their process group are terminated cleanly on timeout or overflow.
pub fn run_bounded(
    mut command: Command,
    timeout: Duration,
    max_bytes: usize,
) -> Result<BoundedCommandResult, std::io::Error> {
    #[cfg(unix)]
    unsafe {
        command.pre_exec(|| {
            libc::setpgid(0, 0);
            Ok(())
        });
    }

    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    let child_pid = child.id() as i32;
    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();

    let read_cap = (max_bytes.saturating_add(1)) as u64;

    let stdout_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut pipe) = stdout_pipe {
            let _ = pipe.take(read_cap).read_to_end(&mut buf);
        }
        buf
    });

    let stderr_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut pipe) = stderr_pipe {
            let _ = pipe.take(read_cap).read_to_end(&mut buf);
        }
        buf
    });

    let start = Instant::now();
    let poll_interval = Duration::from_millis(10);
    let mut timed_out = false;
    let mut exit_code = None;

    loop {
        if exit_code.is_none() {
            match child.try_wait() {
                Ok(Some(status)) => {
                    exit_code = status.code();
                }
                Ok(None) => {}
                Err(e) => {
                    kill_child_and_group(child_pid, &mut child);
                    let _ = stdout_handle.join();
                    let _ = stderr_handle.join();
                    return Err(e);
                }
            }
        }

        let readers_finished = stdout_handle.is_finished() && stderr_handle.is_finished();

        if exit_code.is_some() && readers_finished {
            break;
        }

        if start.elapsed() >= timeout {
            timed_out = true;
            kill_child_and_group(child_pid, &mut child);
            break;
        }

        thread::sleep(poll_interval);
    }

    let raw_stdout = stdout_handle.join().unwrap_or_default();
    let raw_stderr = stderr_handle.join().unwrap_or_default();

    let overflow = raw_stdout.len() > max_bytes || raw_stderr.len() > max_bytes;

    let stdout_slice = if raw_stdout.len() > max_bytes {
        &raw_stdout[..max_bytes]
    } else {
        &raw_stdout[..]
    };

    let stderr_slice = if raw_stderr.len() > max_bytes {
        &raw_stderr[..max_bytes]
    } else {
        &raw_stderr[..]
    };

    let stdout = String::from_utf8_lossy(stdout_slice).trim().to_string();
    let stderr = String::from_utf8_lossy(stderr_slice).trim().to_string();

    let success = !timed_out && !overflow && exit_code == Some(0);

    Ok(BoundedCommandResult {
        success,
        exit_code,
        stdout,
        stderr,
        timed_out,
        overflow,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
