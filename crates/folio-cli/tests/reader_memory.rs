//! Dense markup must not take many times the memory of the document it makes.
#![cfg(target_os = "linux")]

mod common;

use common::{binary, temp_path};
use std::fs;
use std::process::Command;

/// Kilobytes of stack that the Muse reader reserves without using them.
const MUSE_STACK: usize = 1 << 20;

#[test]
fn dense_markup_is_read_within_a_memory_limit() {
    let home = temp_path("memory");
    fs::create_dir_all(&home).unwrap();
    let input = home.join("input");
    // The limits are in kilobytes, and each is well below what the reader took
    // when it kept every word or failed attempt in a list of its own.
    for (format, unit, repeats, limit) in [
        ("twiki", "a ", 400_000, 350_000),
        ("tikiwiki", "a ", 400_000, 350_000),
        ("muse", "a ", 400_000, 400_000 + MUSE_STACK),
        ("jira", "[[a]] ", 100_000, 300_000),
        (
            "jira",
            "*_`[]()<>{}|#~^$\\\"'-=+!&%@:;,.?/",
            10_000,
            300_000,
        ),
        ("textile", "\\_", 250_000, 250_000),
    ] {
        fs::write(&input, unit.repeat(repeats)).unwrap();
        let output = Command::new("/bin/sh")
            .args([
                "-c",
                "ulimit -c 0; ulimit -v \"$1\"; shift; exec \"$@\"",
                "sh",
            ])
            .arg(limit.to_string())
            .arg(binary())
            .args(["-f", format, "-t", "native", "-o", "/dev/null"])
            .arg(&input)
            .current_dir(&home)
            .env_clear()
            .env("HOME", &home)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{format} {unit:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::remove_dir_all(home).unwrap();
}
