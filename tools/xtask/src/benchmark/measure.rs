//! One timed process run with its own resource usage.
//!
//! Peak RSS needs `wait4`, which the standard library does not offer, so a small
//! Python process spawns and reaps the converter. Linux counts the spawning
//! process's memory in the child's `ru_maxrss`, so the helper has to stay small:
//! its size is the floor under every peak (`rss_floor_bytes` in the results).
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// Longest a measured conversion may run, for either tool.
pub(crate) const CONVERSION_TIMEOUT: Duration = Duration::from_secs(60);

const HELPER: &str = r#"
import json, os, signal, sys, time
timeout, errors, evict_count = float(sys.argv[1]), sys.argv[2], int(sys.argv[3])
for path in sys.argv[4:4 + evict_count]:
    descriptor = os.open(path, os.O_RDONLY)
    os.fsync(descriptor)
    os.posix_fadvise(descriptor, 0, 0, os.POSIX_FADV_DONTNEED)
    os.close(descriptor)
command = sys.argv[4 + evict_count:]
actions = [
    (os.POSIX_SPAWN_OPEN, 1, os.devnull, os.O_WRONLY, 0),
    (os.POSIX_SPAWN_OPEN, 2, errors, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600),
]
start = time.perf_counter_ns()
pid = os.posix_spawn(command[0], command, os.environ, file_actions=actions)
signal.signal(signal.SIGALRM, lambda *_: os.kill(pid, signal.SIGKILL))
signal.setitimer(signal.ITIMER_REAL, timeout)
_, status, usage = os.wait4(pid, 0)
elapsed = time.perf_counter_ns() - start
signal.setitimer(signal.ITIMER_REAL, 0)
print(json.dumps({"exit": os.waitstatus_to_exitcode(status), "elapsed_ns": elapsed,
                  "max_rss_bytes": usage.ru_maxrss * 1024,
                  "user_cpu_seconds": usage.ru_utime, "system_cpu_seconds": usage.ru_stime}))
"#;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Sample {
    pub elapsed_ns: u64,
    pub max_rss_bytes: u64,
    pub user_cpu_seconds: f64,
    pub system_cpu_seconds: f64,
}

/// An argv with the environment and directory it runs in.
pub(crate) struct Invocation {
    /// The program first.
    pub argv: Vec<String>,
    pub environment: BTreeMap<String, String>,
    pub directory: PathBuf,
}

impl Invocation {
    /// Times one run. `evict` names files to drop from the page cache first,
    /// which makes the run a cold start. Standard output is discarded; the
    /// conversion writes its result through `-o`.
    pub(crate) fn sample(&self, errors: &Path, evict: &[&Path]) -> Result<Sample, String> {
        self.sample_within(errors, evict, CONVERSION_TIMEOUT)
    }

    fn sample_within(
        &self,
        errors: &Path,
        evict: &[&Path],
        timeout: Duration,
    ) -> Result<Sample, String> {
        let mut command = Command::new("python3");
        command
            .args(["-I", "-S", "-c", HELPER])
            .arg(timeout.as_secs_f64().to_string())
            .arg(errors)
            .arg(evict.len().to_string())
            .args(evict)
            .args(&self.argv)
            .env_clear()
            .envs(&self.environment)
            .env(
                "PATH",
                std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into()),
            )
            .current_dir(&self.directory);
        // The helper enforces the limit; this one only catches a stuck helper.
        let output = crate::output_within(&mut command, timeout + Duration::from_secs(10))
            .map_err(|error| format!("cannot measure with python3: {error}"))?;
        let report: Value = serde_json::from_slice(&output.stdout).map_err(|_| {
            format!(
                "measurement helper failed: {}",
                String::from_utf8_lossy(&output.stderr)
            )
        })?;
        if report["exit"].as_i64() != Some(0) {
            let message = std::fs::read(errors).unwrap_or_default();
            return Err(format!(
                "{:?} exited with {} during measurement: {}",
                self.argv,
                report["exit"],
                String::from_utf8_lossy(&message).trim()
            ));
        }
        let integer = |key: &str| report[key].as_u64().ok_or_else(|| format!("no {key}"));
        let seconds = |key: &str| report[key].as_f64().ok_or_else(|| format!("no {key}"));
        Ok(Sample {
            elapsed_ns: integer("elapsed_ns")?,
            max_rss_bytes: integer("max_rss_bytes")?,
            user_cpu_seconds: seconds("user_cpu_seconds")?,
            system_cpu_seconds: seconds("system_cpu_seconds")?,
        })
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::Invocation;
    use crate::Scratch;
    use std::time::Duration;

    fn shell(script: &str, scratch: &Scratch) -> Invocation {
        Invocation {
            argv: ["/bin/sh", "-c", script].map(str::to_owned).into(),
            environment: Default::default(),
            directory: scratch.0.clone(),
        }
    }

    #[test]
    fn a_sample_reports_time_and_peak_memory_after_evicting_inputs() {
        let scratch = Scratch::new().unwrap();
        let input = scratch.0.join("input");
        std::fs::write(&input, "x").unwrap();
        let sample = shell("sleep 0.05", &scratch)
            .sample(&scratch.0.join("errors"), &[&input])
            .unwrap();
        assert!(sample.elapsed_ns >= 50_000_000);
        assert!(sample.max_rss_bytes > 0);
    }

    #[test]
    fn a_failing_or_hanging_run_is_not_a_sample() {
        let scratch = Scratch::new().unwrap();
        let errors = scratch.0.join("errors");
        let failed = shell("echo broken >&2; exit 3", &scratch)
            .sample(&errors, &[])
            .unwrap_err();
        assert!(
            failed.contains("exited with 3") && failed.contains("broken"),
            "{failed}"
        );
        let hung = shell("exec sleep 30", &scratch)
            .sample_within(&errors, &[], Duration::from_millis(100))
            .unwrap_err();
        assert!(hung.contains("exited with -9"), "{hung}");
    }
}
