//! Helpers shared by the CLI integration tests.
//!
//! Each file in `tests/` is its own test binary. Put a new adapter's CLI tests
//! in a file of their own (`tests/<format>.rs` with `mod common;`) instead of
//! appending to `conversion.rs`, so two adapter branches do not edit one file.

// Every test binary compiles this module and uses a different subset of it.
#![allow(dead_code)]

use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_ID: AtomicU64 = AtomicU64::new(0);

/// The `folioforge` binary built for this test run.
pub fn binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_folioforge"))
}

/// A `folioforge` command with an empty environment, `HOME` set to `home` and no `PATH`.
pub fn isolated_command(home: &Path) -> Command {
    let mut command = Command::new(binary());
    command.env_clear().env("HOME", home).env("PATH", "");
    command
}

/// Runs an isolated `folioforge` with `args`, feeding `input` on stdin.
pub fn run_with_stdin(args: &[&str], input: &[u8], home: &Path) -> Output {
    let mut child = isolated_command(home)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let write_result = child.stdin.take().unwrap().write_all(input);
    let output = child.wait_with_output().unwrap();
    check_stdin_write(write_result, output.status.success()).unwrap_or_else(|error| {
        panic!(
            "feeding test stdin failed: {error}; child status: {}",
            output.status
        )
    });
    output
}

fn check_stdin_write(result: io::Result<()>, child_succeeded: bool) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == ErrorKind::BrokenPipe && !child_succeeded => Ok(()),
        other => other,
    }
}

/// A path under the system temporary directory that no other test uses.
pub fn temp_path(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "folioforge-cli-{}-{}-{label}",
        std::process::id(),
        TEMP_ID.fetch_add(1, Ordering::Relaxed)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stdin_write_policy_only_allows_broken_pipe_after_failure() {
        assert!(check_stdin_write(Ok(()), true).is_ok());
        assert!(check_stdin_write(Ok(()), false).is_ok());
        assert!(check_stdin_write(Err(ErrorKind::BrokenPipe.into()), false).is_ok());
        assert!(check_stdin_write(Err(ErrorKind::BrokenPipe.into()), true).is_err());
        assert!(check_stdin_write(Err(ErrorKind::PermissionDenied.into()), false).is_err());
        assert!(check_stdin_write(Err(ErrorKind::PermissionDenied.into()), true).is_err());
    }
}
