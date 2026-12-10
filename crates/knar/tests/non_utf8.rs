//! `knar check` on a Python file that is not valid UTF-8: one finding shaped like a syntax
//! error at 1:1 (exit 1, not an I/O error), in every output format. `--fix` and `--diff`
//! leave the bytes alone. A missing or unreadable file stays an I/O error (exit 2).

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

/// `# -*- coding: latin-1 -*-`, then `s = "café"` with the byte 0xE9 (not valid UTF-8).
/// The first invalid byte is at index 34 (26 bytes of header, then `s = "caf`).
const LATIN1: &[u8] = b"# -*- coding: latin-1 -*-\ns = \"caf\xe9\"\n";

const MESSAGE: &str = "file is not valid UTF-8: invalid utf-8 sequence of 1 bytes from index 34";

/// Three arms comparing `status`: KNR001, with a safe fix.
const KNR001_CHAIN: &str = "\
if status == 200:
    handle_ok()
elif status == 404:
    handle_missing()
elif status == 500:
    retry()
";

fn write_bytes(dir: &Path, name: &str, content: &[u8]) {
    fs::write(dir.join(name), content).expect("the file is written");
}

fn project() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write_bytes(tmp.path(), "a.py", LATIN1);
    tmp
}

/// Runs `knar check <args>` with `dir` as the working directory.
fn check_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_knar"))
        .arg("check")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("the knar binary runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn assert_bytes_unchanged(dir: &Path) {
    assert_eq!(
        fs::read(dir.join("a.py")).expect("the file is read"),
        LATIN1,
        "the file was changed"
    );
}

// Output formats

#[test]
fn text_reports_the_file_as_a_syntax_error_at_1_1() {
    let tmp = project();

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        format!("a.py:1:1: SyntaxError: {MESSAGE}\nFound 1 error.\n"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(stderr(&output), "");
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn json_reports_one_finding_without_code_or_fix() {
    let tmp = project();

    let output = check_in(tmp.path(), &["a.py", "--output-format", "json"]);

    let value: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "stdout is valid JSON ({error}); stdout: {}; stderr: {}",
            stdout(&output),
            stderr(&output)
        )
    });
    let expected: Value = serde_json::json!([{
        "code": null,
        "message": MESSAGE,
        "filename": "a.py",
        "location": {"row": 1, "column": 1},
        "end_location": {"row": 1, "column": 1},
        "fix": null
    }]);
    assert_eq!(value, expected);
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn github_reports_a_syntax_error_annotation() {
    let tmp = project();

    let output = check_in(tmp.path(), &["a.py", "--output-format", "github"]);

    assert_eq!(
        stdout(&output),
        format!(
            "::error title=knar (syntax error),file=a.py,line=1,col=1,endLine=1,endColumn=1\
             ::a.py:1:1: SyntaxError: {MESSAGE}\n"
        ),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn concise_reports_the_same_lines_as_text() {
    let tmp = project();

    let output = check_in(tmp.path(), &["a.py", "--output-format", "concise"]);

    assert_eq!(
        stdout(&output),
        format!("a.py:1:1: SyntaxError: {MESSAGE}\nFound 1 error.\n"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(output.status.code(), Some(1));
}

// Mixed with a finding

#[test]
fn a_non_utf8_file_and_a_file_with_a_finding_count_two_and_exit_1() {
    let tmp = project();
    fs::write(tmp.path().join("b.py"), KNR001_CHAIN).expect("the file is written");

    let output = check_in(tmp.path(), &["a.py", "b.py"]);

    assert_eq!(
        stdout(&output),
        format!(
            "a.py:1:1: SyntaxError: {MESSAGE}\n\
             b.py:1:1: KNR001 [*] Convert `if`/`elif` chain on `status` to `match`\n\
             Found 2 errors.\n\
             [*] 1 fixable with the `--fix` option.\n"
        ),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn a_non_utf8_file_does_not_stop_the_other_files_from_being_fixed() {
    let tmp = project();
    fs::write(tmp.path().join("b.py"), KNR001_CHAIN).expect("the file is written");

    let output = check_in(tmp.path(), &["a.py", "b.py", "--fix"]);

    assert_eq!(
        stdout(&output),
        format!(
            "a.py:1:1: SyntaxError: {MESSAGE}\n\
             Found 2 errors (1 fixed, 1 remaining).\n"
        ),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(output.status.code(), Some(1));
    assert_bytes_unchanged(tmp.path());
    let fixed = fs::read_to_string(tmp.path().join("b.py")).expect("b.py is read");
    assert!(fixed.starts_with("match status:"), "b.py: {fixed}");
}

// --fix and --diff behave as they do for a file with a syntax error

#[test]
fn fix_leaves_the_bytes_alone_and_prints_the_finding() {
    let tmp = project();

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(
        stdout(&output),
        format!("a.py:1:1: SyntaxError: {MESSAGE}\nFound 1 error.\n"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(output.status.code(), Some(1));
    assert_bytes_unchanged(tmp.path());
}

#[test]
fn diff_prints_nothing_exits_0_and_leaves_the_bytes_alone() {
    // A file with a syntax error prints no diff and no finding under `--diff`, and exits 0.
    let tmp = project();

    let output = check_in(tmp.path(), &["a.py", "--diff"]);

    assert_eq!(stdout(&output), "", "stderr: {}", stderr(&output));
    assert_eq!(stderr(&output), "");
    assert_eq!(output.status.code(), Some(0));
    assert_bytes_unchanged(tmp.path());
}

// I/O errors stay exit 2

#[test]
fn a_missing_named_file_is_still_an_io_error() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");

    let output = check_in(tmp.path(), &["missing.py"]);

    assert_eq!(stdout(&output), "");
    assert_eq!(
        stderr(&output),
        "error: missing.py: No such file or directory\n"
    );
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn an_unreadable_file_is_still_an_io_error() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write_bytes(tmp.path(), "u.py", b"x = 1\n");
    let path = tmp.path().join("u.py");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).expect("the mode is set");
    if fs::read(&path).is_ok() {
        // Running as root: permissions do not stop the read.
        return;
    }

    let output = check_in(tmp.path(), &["u.py"]);

    assert_eq!(
        stderr(&output),
        "error: Failed to read u.py: Permission denied (os error 13)\n"
    );
    assert_eq!(output.status.code(), Some(2));
}
