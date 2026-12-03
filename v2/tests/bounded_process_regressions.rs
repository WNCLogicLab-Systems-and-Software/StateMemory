use statememory::bounded_process::run_bounded;
use std::process::Command;
use std::time::{Duration, Instant};

fn python(source: &str) -> Command {
    let mut cmd = Command::new("python3");
    cmd.args(["-c", source]);
    cmd
}

#[test]
fn bounded_exact_cap_and_one_byte_over() {
    for (size, overflow) in [(64, false), (65, true)] {
        let result = run_bounded(
            python(&format!("import os; os.write(1,b'x'*{size})")),
            Duration::from_secs(2),
            64,
        )
        .unwrap();
        assert_eq!(result.overflow, overflow);
        assert_eq!(result.stdout.len(), 64);
        assert_eq!(result.success, !overflow);
    }
}

#[test]
fn bounded_infinite_stdout_stops_on_overflow_before_deadline() {
    let start = Instant::now();
    let result = run_bounded(
        python("import os\nwhile True: os.write(1,b'x'*4096)"),
        Duration::from_secs(2),
        64,
    )
    .unwrap();
    assert!(result.overflow);
    assert!(
        !result.timed_out,
        "output limit must terminate execution before the deadline"
    );
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn bounded_infinite_stderr_stops_on_overflow_before_deadline() {
    let result = run_bounded(
        python("import os\nwhile True: os.write(2,b'x'*4096)"),
        Duration::from_secs(2),
        64,
    )
    .unwrap();
    assert!(result.overflow);
    assert!(!result.timed_out);
}

#[test]
fn bounded_concurrent_streams_do_not_deadlock() {
    let result = run_bounded(python("import os,threading\nt=threading.Thread(target=lambda:os.write(2,b'e'*65536)); t.start(); os.write(1,b'o'*65536); t.join()"), Duration::from_secs(2), 65536).unwrap();
    assert!(result.success);
    assert_eq!(result.stdout.len(), 65536);
    assert_eq!(result.stderr.len(), 65536);
}

#[test]
fn bounded_signaled_exit_is_not_timeout() {
    let start = Instant::now();
    let result = run_bounded(
        python("import os,signal; os.kill(os.getpid(),signal.SIGKILL)"),
        Duration::from_secs(2),
        64,
    )
    .unwrap();
    assert!(!result.success);
    assert_eq!(result.exit_code, None);
    assert!(
        !result.timed_out,
        "a signaled exit is complete, not a running process"
    );
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn bounded_escaped_descendant_pipe_respects_deadline() {
    // The synthetic escaped process self-expires even with the old hanging implementation.
    let start = Instant::now();
    let result = run_bounded(python("import os,time\npid=os.fork()\nif pid==0:\n os.setsid(); time.sleep(2); os._exit(0)\nos._exit(0)"), Duration::from_millis(80), 64).unwrap();
    assert!(result.timed_out);
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "escaped inherited pipe delayed completion: {:?}",
        start.elapsed()
    );
}

#[test]
fn bounded_timeout_reaps_direct_child() {
    let result = run_bounded(
        python("import os,time; print(os.getpid(),flush=True); time.sleep(5)"),
        Duration::from_millis(80),
        64,
    )
    .unwrap();
    assert!(result.timed_out);
    let pid: i32 = result.stdout.parse().unwrap();
    let mut status = 0;
    assert_eq!(
        unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) },
        -1
    );
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ECHILD)
    );
}

#[test]
fn bounded_nonzero_preserves_bounded_capture_without_success() {
    let result = run_bounded(python("import sys; print('SYNTHETIC_PRIVATE_CANARY'); print('SYNTHETIC_ERROR_CANARY',file=sys.stderr); sys.exit(42)"), Duration::from_secs(2), 64).unwrap();
    assert!(!result.success);
    assert_eq!(result.exit_code, Some(42));
    assert!(!result.timed_out);
    assert!(!result.overflow);
    assert_eq!(result.stdout, "SYNTHETIC_PRIVATE_CANARY");
}

#[test]
fn bounded_missing_and_nonexecutable_fail_to_spawn() {
    let temp = tempfile::tempdir().unwrap();
    assert_eq!(
        run_bounded(
            Command::new(temp.path().join("missing")),
            Duration::from_secs(1),
            64
        )
        .unwrap_err()
        .kind(),
        std::io::ErrorKind::NotFound
    );
    let file = temp.path().join("not-executable");
    std::fs::write(&file, b"synthetic").unwrap();
    assert_eq!(
        run_bounded(Command::new(file), Duration::from_secs(1), 64)
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::PermissionDenied
    );
}

#[test]
fn bounded_stdin_is_closed() {
    let result = run_bounded(
        python("import sys; assert sys.stdin.buffer.read()==b''; print('closed')"),
        Duration::from_secs(1),
        64,
    )
    .unwrap();
    assert!(result.success);
    assert_eq!(result.stdout, "closed");
}

#[test]
fn bounded_repeated_failures_do_not_accumulate_resources() {
    fn count(path: &str) -> usize {
        std::fs::read_dir(path).unwrap().count()
    }
    let fd_before = count("/proc/self/fd");
    let threads_before = count("/proc/self/task");
    let start = Instant::now();
    for _ in 0..30 {
        let result = run_bounded(
            python("import os\nwhile True: os.write(1,b'x'*4096)"),
            Duration::from_millis(100),
            64,
        )
        .unwrap();
        assert!(result.overflow);
        assert!(
            run_bounded(
                python("import time; time.sleep(5)"),
                Duration::from_millis(10),
                64
            )
            .unwrap()
            .timed_out
        );
        assert!(
            !run_bounded(
                python("import os,signal; os.kill(os.getpid(),signal.SIGKILL)"),
                Duration::from_secs(1),
                64
            )
            .unwrap()
            .timed_out
        );
        assert!(run_bounded(
            Command::new("/synthetic-no-such-program"),
            Duration::from_secs(1),
            64
        )
        .is_err());
    }
    let fd_after = count("/proc/self/fd");
    let threads_after = count("/proc/self/task");
    eprintln!("synthetic resource measurement: repetitions=30 fd_before={fd_before} fd_after={fd_after} threads_before={threads_before} threads_after={threads_after} elapsed_ms={}", start.elapsed().as_millis());
    assert_eq!(fd_before, fd_after);
    assert_eq!(threads_before, threads_after);
    let mut status = 0;
    assert_eq!(unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) }, -1);
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ECHILD)
    );
}

#[test]
fn bounded_observed_overflow_terminates_a_child_that_keeps_running() {
    let start = Instant::now();
    let result = run_bounded(
        python("import os,time; os.write(1,b'x'*65); time.sleep(5)"),
        Duration::from_secs(2),
        64,
    )
    .unwrap();
    assert!(result.overflow);
    assert!(
        !result.timed_out,
        "observed output overflow must be acted on before deadline"
    );
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn bounded_structured_status_and_spawn_classes_are_safe() {
    use statememory::bounded_process::{
        classify_spawn_error, BoundedCommandStatus as Status, CommandSpawnFailure,
    };
    for (source, expected) in [
        ("print('ok')", Status::Success),
        ("import sys; sys.exit(42)", Status::NonzeroExit),
        (
            "import os,signal; os.kill(os.getpid(),signal.SIGKILL)",
            Status::SignaledExit,
        ),
        ("import time; time.sleep(5)", Status::Timeout),
        ("print('x'*65)", Status::OutputLimit),
    ] {
        let result = run_bounded(python(source), Duration::from_millis(100), 64).unwrap();
        assert_eq!(result.status(), expected);
        assert!(!format!("{:?}", result.status()).contains("SYNTHETIC_PRIVATE_CANARY"));
    }
    assert_eq!(
        classify_spawn_error(&std::io::Error::from_raw_os_error(libc::ENOENT)),
        CommandSpawnFailure::Unavailable
    );
    assert_eq!(
        classify_spawn_error(&std::io::Error::from_raw_os_error(libc::EACCES)),
        CommandSpawnFailure::PermissionDenied
    );
    assert_eq!(
        classify_spawn_error(&std::io::Error::other("SYNTHETIC_PRIVATE_CANARY")),
        CommandSpawnFailure::Other
    );
}

#[test]
fn bounded_stderr_exact_cap_and_one_byte_over() {
    for (size, overflow) in [(64, false), (65, true)] {
        let result = run_bounded(
            python(&format!("import os; os.write(2,b'e'*{size})")),
            Duration::from_secs(2),
            64,
        )
        .unwrap();
        assert_eq!(result.overflow, overflow);
        assert_eq!(result.stderr.len(), 64);
        assert_eq!(result.success, !overflow);
    }
}

#[test]
fn bounded_malformed_utf8_stays_detectable_within_cap() {
    let result = run_bounded(
        python("import os; os.write(1,b'1'*63+b'\\xff'); os.write(2,b'\\xff'*64)"),
        Duration::from_secs(2),
        64,
    )
    .unwrap();
    assert!(
        result.success,
        "semantic output validation belongs to the collector"
    );
    assert!(result.stdout.contains('\u{fffd}'));
    assert!(result.stderr.contains('\u{fffd}'));
    assert!(result.stdout.len() <= 64);
    assert!(result.stderr.len() <= 64);
}

#[test]
fn bounded_zero_cap_and_invalid_cap_are_controlled() {
    let result = run_bounded(python("pass"), Duration::from_secs(1), 0).unwrap();
    assert!(result.success);
    let result = run_bounded(python("print('x')"), Duration::from_secs(1), 0).unwrap();
    assert!(result.overflow);
    assert!(result.stdout.is_empty());
    let error = run_bounded(python("pass"), Duration::from_secs(1), usize::MAX).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
}

#[test]
fn bounded_timeout_terminates_descendants_in_original_process_group() {
    let result = run_bounded(python("import os,time\npid=os.fork()\nif pid==0:\n time.sleep(5); os._exit(0)\nprint(pid,flush=True); time.sleep(5)"), Duration::from_millis(100), 64).unwrap();
    assert!(result.timed_out);
    let pid: i32 = result.stdout.parse().unwrap();
    let start = Instant::now();
    loop {
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
            Ok(stat) if stat.split_once(") ").unwrap().1.starts_with('Z') => break,
            state => {
                assert!(
                    start.elapsed() < Duration::from_secs(1),
                    "same-group descendant is still running: {state:?}"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

#[test]
fn bounded_completed_probe_terminates_same_group_descendants_with_closed_pipes() {
    for exit_code in [0, 42] {
        let source = format!("import os,time\npid=os.fork()\nif pid==0:\n os.close(1); os.close(2); time.sleep(2); os._exit(0)\nprint(pid,flush=True); os._exit({exit_code})");
        let result = run_bounded(python(&source), Duration::from_secs(1), 64).unwrap();
        assert_eq!(result.exit_code, Some(exit_code));
        let pid: i32 = result.stdout.parse().unwrap();
        // SIGKILL delivery is synchronous, process-state transition is not.
        // Require termination within a short bound rather than racing /proc.
        let stop_deadline = Instant::now() + Duration::from_millis(100);
        let running = loop {
            let running = std::fs::read_to_string(format!("/proc/{pid}/stat"))
                .is_ok_and(|stat| !stat.split_once(") ").unwrap().1.starts_with('Z'));
            if !running || Instant::now() >= stop_deadline {
                break running;
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        if running {
            // Finite disposable fixture cleanup before asserting the regression.
            unsafe {
                libc::kill(pid, libc::SIGKILL);
            }
        }
        assert!(
            !running,
            "completed probe left same-group descendant running beyond cleanup bound"
        );
    }
}
