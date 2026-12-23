//! Markup that is opened over and over and never closed must not take time
//! that grows with the square of its length.

mod common;

use common::{isolated_command, temp_path};
use std::fs;
use std::process::Stdio;
use std::time::{Duration, Instant};

const REPEATS: usize = 5_000;
/// Far more than any of these needs, and far less than the quadratic readers
/// took.
const LIMIT: Duration = Duration::from_secs(60);

#[test]
fn unclosed_markup_is_read_in_reasonable_time() {
    let home = temp_path("repeated");
    fs::create_dir_all(&home).unwrap();
    for (format, mark) in [
        ("creole", "|a|\n"),
        ("dokuwiki", "'a "),
        ("dokuwiki", "= a\n"),
        ("man", "a\n"),
        ("markdown", "'a "),
        ("markdown", "[a]("),
        ("markdown_strict", "<pre>"),
        ("mediawiki", "[[a "),
        ("mediawiki", "{{{a\n"),
        ("muse", "* a\n"),
        ("muse", "<div>\n"),
        ("rst", "{{a|"),
        ("twiki", "=a "),
        ("twiki", "{{a|"),
        ("vimwiki", "{{a|"),
        ("vimwiki", "%{a}"),
    ] {
        let input = home.join("input");
        fs::write(&input, mark.repeat(REPEATS)).unwrap();
        let mut child = isolated_command(&home)
            .args(["-f", format, "-t", "native", "-o", "output"])
            .arg(&input)
            .current_dir(&home)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if start.elapsed() > LIMIT {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("{format}: {mark:?} takes too long");
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(status.success(), "{format}: {mark:?}");
    }
    fs::remove_dir_all(home).unwrap();
}
