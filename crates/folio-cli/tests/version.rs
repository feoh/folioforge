use std::process::Command;

#[test]
fn version_does_not_require_external_engines() {
    let output = Command::new(env!("CARGO_BIN_EXE_folioforge"))
        .arg("--version")
        .env("PATH", "")
        .output()
        .expect("run folioforge");

    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "folioforge 0.1.0"
    );
}
