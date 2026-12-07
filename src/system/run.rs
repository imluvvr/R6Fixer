//! Running external commands with a timeout and no console window.

use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);

/// Read a child pipe to the end on its own thread, so a chatty child can never block on a
/// full pipe while we wait for it to exit.
fn drain(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).trim().to_string()
    })
}

/// Run `program args...`. Returns `(exited_successfully, stdout + stderr)`.
/// A command that cannot start, or outlives `timeout` (it is killed), returns `false`.
pub fn run(program: &str, args: &[&str], timeout: Duration) -> (bool, String) {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return (false, format!("{program}: {error}")),
    };

    // Drain both pipes on their own threads so a chatty child can never block on a full pipe.
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => thread::sleep(Duration::from_millis(25)),
            Err(error) => return (false, error.to_string()),
        }
    };

    let stdout = stdout.join().unwrap_or_default();
    let stderr = stderr.join().unwrap_or_default();
    let output = [stdout, stderr].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n");

    match status {
        Some(status) => (status.success(), output),
        None => (false, format!("{program} timed out after {}s", timeout.as_secs())),
    }
}

pub fn run_default(program: &str, args: &[&str]) -> (bool, String) {
    run(program, args, DEFAULT_TIMEOUT)
}

pub fn powershell(script: &str, timeout: Duration) -> (bool, String) {
    run("powershell", &["-NoProfile", "-Command", script], timeout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn captures_output_and_exit_status() {
        assert_eq!(run("sh", &["-c", "echo out; echo err >&2"], DEFAULT_TIMEOUT), (true, "out\nerr".into()));
        let (ok, output) = run("sh", &["-c", "echo nope; exit 3"], DEFAULT_TIMEOUT);
        assert!(!ok);
        assert_eq!(output, "nope");
    }

    #[cfg(unix)]
    #[test]
    fn kills_commands_that_outlive_the_timeout() {
        let started = Instant::now();
        let (ok, output) = run("sleep", &["30"], Duration::from_millis(200));
        assert!(!ok);
        assert!(output.contains("timed out"));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn missing_program_is_an_error_not_a_panic() {
        let (ok, output) = run("definitely-not-a-real-program-r6", &[], DEFAULT_TIMEOUT);
        assert!(!ok);
        assert!(output.contains("definitely-not-a-real-program-r6"));
    }
}
