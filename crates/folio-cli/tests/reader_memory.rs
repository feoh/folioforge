//! Dense markup must not take many times the memory of the document it makes.
#![cfg(target_os = "linux")]

mod common;

use common::{binary, temp_path};
use std::fs;
use std::path::Path;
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
        convert_within(&home, &input, limit, format, "native");
    }
    fs::remove_dir_all(home).unwrap();
}

/// Cells of 100,000 characters once took more than 4 GB in ANSI output.
#[test]
fn tables_with_long_cells_are_written_within_a_memory_limit() {
    let home = temp_path("memory-cells");
    fs::create_dir_all(&home).unwrap();
    let input = home.join("input");
    let cells = ["x".repeat(100_000), "word ".repeat(20_000)];
    let row: String = cells
        .iter()
        .map(|cell| format!("<td>{cell}</td>"))
        .collect();
    let rows = format!("<tr>{row}{row}</tr>").repeat(3);
    fs::write(&input, format!("<table>{rows}</table>")).unwrap();
    for writer in ["ansi", "plain"] {
        convert_within(&home, &input, 1_000_000, "html", writer);
    }
    fs::remove_dir_all(home).unwrap();
}

/// Convert a file with this many kilobytes of address space.
fn convert_within(home: &Path, input: &Path, limit: usize, from: &str, to: &str) {
    let output = Command::new("/bin/sh")
        .args([
            "-c",
            "ulimit -c 0; ulimit -v \"$1\"; shift; exec \"$@\"",
            "sh",
        ])
        .arg(limit.to_string())
        .arg(binary())
        .args(["-f", from, "-t", to, "-o", "/dev/null"])
        .arg(input)
        .current_dir(home)
        .env_clear()
        .env("HOME", home)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{from} to {to}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
