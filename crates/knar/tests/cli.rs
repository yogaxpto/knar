use std::process::Command;

fn knar(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_knar"))
        .args(args)
        .output()
        .expect("the knar binary runs")
}

#[test]
fn prints_its_version() {
    let output = knar(&["--version"]);
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.trim(), format!("knar {}", env!("CARGO_PKG_VERSION")));
}

#[test]
fn rejects_an_unknown_argument_with_exit_code_2() {
    let output = knar(&["--no-such-flag"]);
    assert_eq!(output.status.code(), Some(2));
}
