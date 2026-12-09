//! `knar check`: discovery, parsing, syntax-error output, JSON shape and exit codes.

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::Value;

/// Valid source.
const VALID: &str = "x = 1\nprint(x)\n";
/// One syntax error, on line 3.
const BAD_ON_LINE_3: &str = "x = 1\ny = 2\nif x ==:\n    pass\n";

/// Runs `knar check <args>` with `dir` as the working directory.
fn check_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_knar"))
        .arg("check")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("the knar binary runs")
}

fn write(dir: &Path, relative: &str, content: &str) {
    let path = dir.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("the parent directory is created");
    }
    fs::write(path, content).expect("the file is written");
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A parsed `{path}:{row}:{col}: SyntaxError: {message}` line.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Finding {
    path: String,
    row: usize,
    column: usize,
    message: String,
}

fn parse_finding(line: &str) -> Option<Finding> {
    let (location, message) = line.split_once(": SyntaxError: ")?;
    let mut parts = location.rsplitn(3, ':');
    let column = parts.next()?.parse().ok()?;
    let row = parts.next()?.parse().ok()?;
    let path = parts.next()?.to_string();
    Some(Finding {
        path,
        row,
        column,
        message: message.to_string(),
    })
}

/// Every diagnostic line of a text report, in the order printed.
fn findings(stdout: &str) -> Vec<Finding> {
    stdout.lines().filter_map(parse_finding).collect()
}

fn json_array(output: &Output) -> Vec<Value> {
    let value: Value = serde_json::from_slice(&output.stdout).expect("stdout is valid JSON");
    match value {
        Value::Array(items) => items,
        other => panic!("expected a JSON array, got {other}"),
    }
}

#[test]
fn clean_tree_passes_with_exit_0() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", VALID);
    write(tmp.path(), "pkg/b.py", VALID);

    let text = check_in(tmp.path(), &["a.py", "pkg"]);
    assert_eq!(stdout(&text).trim_end(), "All checks passed!");
    assert_eq!(stderr(&text), "");
    assert_eq!(text.status.code(), Some(0));

    let json = check_in(tmp.path(), &["a.py", "pkg", "--output-format", "json"]);
    assert_eq!(json_array(&json), Vec::<Value>::new());
    assert_eq!(json.status.code(), Some(0));
}

#[test]
fn no_python_files_warns_and_exits_0() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "docs/notes.txt", "not python (\n");
    write(tmp.path(), "docs/README.md", "# title\n");

    let output = check_in(tmp.path(), &["docs"]);
    assert_eq!(stdout(&output).trim_end(), "All checks passed!");
    assert!(
        stderr(&output).contains("warning: No Python files found"),
        "stderr was: {}",
        stderr(&output)
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn single_syntax_error_is_reported_with_exit_1() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", BAD_ON_LINE_3);

    let output = check_in(tmp.path(), &["a.py"]);
    let out = stdout(&output);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "stdout was: {out}");

    let found = parse_finding(lines[0]).unwrap_or_else(|| {
        panic!(
            "not a `a.py:<row>:<col>: SyntaxError: <message>` line: {}",
            lines[0]
        )
    });
    assert_eq!(found.path, "a.py");
    assert_eq!(found.row, 3);
    assert!(found.column >= 1);
    assert!(!found.message.trim().is_empty());
    assert_eq!(lines[1], "Found 1 error.");
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn mixed_tree_reports_sorted_errors_with_exit_1() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "z.py", "x = = 1\n");
    write(tmp.path(), "pkg/a.py", "x = = 1\ny = 2\nz = = 3\n");
    write(tmp.path(), "b.py", "x = 1\ny = = 2\n");
    write(tmp.path(), "c.py", VALID);
    write(tmp.path(), "pkg/ok.py", VALID);
    let args = ["z.py", "pkg", "b.py", "c.py"];

    let text = check_in(tmp.path(), &args);
    let out = stdout(&text);
    let found = findings(&out);
    let order: Vec<(&str, usize)> = found.iter().map(|f| (f.path.as_str(), f.row)).collect();
    assert_eq!(
        order,
        vec![("b.py", 2), ("pkg/a.py", 1), ("pkg/a.py", 3), ("z.py", 1)],
        "stdout was: {out}"
    );
    assert_eq!(
        out.lines().count(),
        5,
        "one line per error plus the summary: {out}"
    );
    assert_eq!(out.lines().last(), Some("Found 4 errors."));
    assert_eq!(text.status.code(), Some(1));

    let mut json_args = args.to_vec();
    json_args.extend(["--output-format", "json"]);
    let json = check_in(tmp.path(), &json_args);
    let items = json_array(&json);
    let json_order: Vec<(String, u64)> = items
        .iter()
        .map(|item| {
            (
                item["filename"]
                    .as_str()
                    .expect("filename is a string")
                    .to_string(),
                item["location"]["row"].as_u64().expect("row is an integer"),
            )
        })
        .collect();
    assert_eq!(
        json_order,
        vec![
            ("b.py".to_string(), 2),
            ("pkg/a.py".to_string(), 1),
            ("pkg/a.py".to_string(), 3),
            ("z.py".to_string(), 1),
        ]
    );
    assert_eq!(json.status.code(), Some(1));
}

#[test]
fn json_objects_have_the_documented_shape() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", BAD_ON_LINE_3);

    let text = check_in(tmp.path(), &["a.py"]);
    let text_path = findings(&stdout(&text))
        .pop()
        .expect("the text report has one finding")
        .path;

    let output = check_in(tmp.path(), &["a.py", "--output-format", "json"]);
    assert_eq!(output.status.code(), Some(1));
    let items = json_array(&output);
    assert_eq!(items.len(), 1);
    let item = items[0].as_object().expect("each entry is an object");

    let mut keys: Vec<&str> = item.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "code",
            "end_location",
            "filename",
            "fix",
            "location",
            "message"
        ]
    );

    assert!(item["code"].is_null());
    assert!(item["fix"].is_null());
    assert!(
        !item["message"]
            .as_str()
            .expect("message is a string")
            .is_empty()
    );
    assert_eq!(item["filename"].as_str(), Some(text_path.as_str()));
    assert_eq!(item["filename"].as_str(), Some("a.py"));

    for key in ["location", "end_location"] {
        let location = item[key]
            .as_object()
            .unwrap_or_else(|| panic!("{key} is an object"));
        let mut inner: Vec<&str> = location.keys().map(String::as_str).collect();
        inner.sort_unstable();
        assert_eq!(inner, ["column", "row"], "keys of {key}");
        for coordinate in ["row", "column"] {
            let n = location[coordinate]
                .as_u64()
                .unwrap_or_else(|| panic!("{key}.{coordinate} is an integer"));
            assert!(n >= 1, "{key}.{coordinate} is 1-based");
        }
    }
    assert_eq!(item["location"]["row"].as_u64(), Some(3));
}

#[test]
fn gitignored_file_is_skipped_unless_named() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "src/.gitignore", "ignored.py\n");
    write(tmp.path(), "src/ignored.py", BAD_ON_LINE_3);
    write(tmp.path(), "src/kept.py", BAD_ON_LINE_3);

    let walked = check_in(tmp.path(), &["src"]);
    let out = stdout(&walked);
    let found = findings(&out);
    assert_eq!(found.len(), 1, "stdout was: {out}");
    assert_eq!(found[0].path, "src/kept.py");
    assert!(!out.contains("ignored.py"), "stdout was: {out}");
    assert_eq!(out.lines().last(), Some("Found 1 error."));
    assert_eq!(walked.status.code(), Some(1));

    let named = check_in(tmp.path(), &["src/ignored.py"]);
    let out = stdout(&named);
    let found = findings(&out);
    assert_eq!(found.len(), 1, "stdout was: {out}");
    assert_eq!(found[0].path, "src/ignored.py");
    assert_eq!(named.status.code(), Some(1));
}

#[test]
fn no_paths_checks_the_current_directory() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", BAD_ON_LINE_3);
    write(tmp.path(), "ok.py", VALID);

    let output = check_in(tmp.path(), &[]);
    let out = stdout(&output);
    let found = findings(&out);
    assert_eq!(found.len(), 1, "stdout was: {out}");
    assert_eq!(found[0].path, "a.py");
    assert_eq!(found[0].row, 3);
    assert_eq!(out.lines().last(), Some("Found 1 error."));
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn missing_path_exits_2() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "ok.py", VALID);

    let output = check_in(tmp.path(), &["ok.py", "nope.py"]);
    assert_eq!(stdout(&output), "");
    let err = stderr(&output);
    assert_eq!(err.lines().count(), 1, "stderr was: {err}");
    assert!(err.starts_with("error: "), "stderr was: {err}");
    assert!(err.contains("nope.py"), "stderr was: {err}");
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn unreadable_file_is_reported_and_exits_2() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "locked.py", VALID);
    write(tmp.path(), "bad.py", BAD_ON_LINE_3);
    let locked = tmp.path().join("locked.py");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("the file is locked");
    if fs::read(&locked).is_ok() {
        // Running as root: permissions do not apply, so the case cannot be built.
        return;
    }

    let output = check_in(tmp.path(), &["locked.py", "bad.py"]);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).expect("the file is unlocked");

    let err = stderr(&output);
    assert!(
        err.contains("error: Failed to read locked.py"),
        "stderr was: {err}"
    );
    let out = stdout(&output);
    let found = findings(&out);
    assert_eq!(found.len(), 1, "stdout was: {out}");
    assert_eq!(found[0].path, "bad.py");
    assert_eq!(found[0].row, 3);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn invalid_output_format_exits_2() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", VALID);

    let output = check_in(tmp.path(), &["a.py", "--output-format", "xml"]);
    assert_eq!(stdout(&output), "");
    let err = stderr(&output);
    assert!(err.contains("xml"), "stderr was: {err}");
    assert!(
        !err.contains("unrecognized subcommand"),
        "stderr was: {err}"
    );
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn stub_files_are_checked() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pkg/good.pyi", "def f(x: int) -> int: ...\n");
    write(
        tmp.path(),
        "pkg/stub.pyi",
        "def f(x: int) -> int: ...\nclass C(:\n    ...\n",
    );

    let output = check_in(tmp.path(), &["pkg"]);
    let out = stdout(&output);
    let found = findings(&out);
    assert!(!found.is_empty(), "stdout was: {out}");
    assert!(
        found.iter().all(|f| f.path == "pkg/stub.pyi"),
        "stdout was: {out}"
    );
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn output_is_deterministic_and_sorted_across_runs() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    let mut bad_paths = Vec::new();
    for i in 0..30 {
        let relative = format!("d{}/file_{i:02}.py", i % 3);
        if i % 3 == 1 || i % 7 == 0 {
            write(tmp.path(), &relative, "x = 1\ny = = 2\nz = = 3\n");
            bad_paths.push(relative);
        } else {
            write(tmp.path(), &relative, VALID);
        }
    }
    bad_paths.sort();
    let args = ["d2", "d0", "d1"];

    let first = check_in(tmp.path(), &args);
    assert_eq!(first.status.code(), Some(1));
    let first_out = stdout(&first);

    for _ in 0..2 {
        let again = check_in(tmp.path(), &args);
        assert_eq!(again.status.code(), Some(1));
        assert_eq!(stdout(&again), first_out);
    }

    let found = findings(&first_out);
    let mut sorted: Vec<&Finding> = found.iter().collect();
    sorted.sort();
    assert_eq!(found.iter().collect::<Vec<_>>(), sorted, "output is sorted");

    let mut paths: Vec<&str> = found.iter().map(|f| f.path.as_str()).collect();
    paths.dedup();
    assert_eq!(paths, bad_paths);
    assert_eq!(found.len(), bad_paths.len() * 2);
    assert_eq!(
        first_out.lines().last().map(str::to_string),
        Some(format!("Found {} errors.", found.len()))
    );
}

/// Waits for `child` for at most `limit`; kills it and fails the test when it takes longer.
fn wait_within(child: &mut Child, limit: Duration) -> ExitStatus {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().expect("the child can be polled") {
            return status;
        }
        if start.elapsed() > limit {
            child.kill().expect("the hung child is killed");
            child.wait().expect("the killed child is reaped");
            panic!("knar did not exit within {limit:?}");
        }
        sleep(Duration::from_millis(20));
    }
}

/// Like `check_in`, but fails instead of hanging.
fn check_in_within(dir: &Path, args: &[&str], limit: Duration) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_knar"))
        .arg("check")
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the knar binary runs");
    let status = wait_within(&mut child, limit);
    let mut out = Vec::new();
    let mut err = Vec::new();
    child
        .stdout
        .take()
        .expect("stdout is piped")
        .read_to_end(&mut out)
        .expect("stdout is read");
    child
        .stderr
        .take()
        .expect("stderr is piped")
        .read_to_end(&mut err)
        .expect("stderr is read");
    Output {
        status,
        stdout: out,
        stderr: err,
    }
}

#[test]
fn dot_and_a_named_file_list_the_file_once() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", BAD_ON_LINE_3);

    let output = check_in(tmp.path(), &[".", "a.py"]);
    let out = stdout(&output);
    let found = findings(&out);
    assert_eq!(found.len(), 1, "stdout was: {out}");
    assert_eq!(found[0].path, "a.py");
    assert_eq!(out.lines().last(), Some("Found 1 error."));
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn unreadable_subdirectory_is_reported_once_and_exits_2() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "locked/inside.py", BAD_ON_LINE_3);
    write(tmp.path(), "other/bad.py", BAD_ON_LINE_3);
    let locked = tmp.path().join("locked");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000))
        .expect("the directory is locked");
    if fs::read_dir(&locked).is_ok() {
        // Running as root: permissions do not apply, so the case cannot be built.
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755))
            .expect("the directory is unlocked");
        return;
    }

    let output = check_in(tmp.path(), &["."]);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755))
        .expect("the directory is unlocked");

    let err = stderr(&output);
    let error_lines: Vec<&str> = err.lines().filter(|l| l.starts_with("error:")).collect();
    assert_eq!(error_lines.len(), 1, "stderr was: {err}");
    assert!(error_lines[0].contains("locked"), "stderr was: {err}");
    let out = stdout(&output);
    let found = findings(&out);
    assert_eq!(found.len(), 1, "stdout was: {out}");
    assert_eq!(found[0].path, "other/bad.py");
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn symlinked_python_file_in_a_walked_directory_is_reported() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "outside/real.py", BAD_ON_LINE_3);
    fs::create_dir(tmp.path().join("src")).expect("the directory is created");
    symlink("../outside/real.py", tmp.path().join("src/link.py")).expect("the symlink is created");

    let output = check_in(tmp.path(), &["src"]);
    let out = stdout(&output);
    let found = findings(&out);
    assert_eq!(found.len(), 1, "stdout was: {out}");
    assert_eq!(found[0].path, "src/link.py");
    assert_eq!(found[0].row, 3);
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn named_fifo_is_rejected_without_hanging() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    let made = Command::new("mkfifo")
        .arg(tmp.path().join("pipe.py"))
        .status();
    if !matches!(made, Ok(status) if status.success()) {
        // mkfifo is not available here, so the case cannot be built.
        return;
    }

    let output = check_in_within(tmp.path(), &["pipe.py"], Duration::from_secs(10));
    assert_eq!(
        stderr(&output).trim_end(),
        "error: pipe.py: Not a regular file"
    );
    assert_eq!(stdout(&output), "");
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn unreadable_file_among_valid_files_does_not_print_all_checks_passed() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "locked.py", VALID);
    write(tmp.path(), "ok.py", VALID);
    let locked = tmp.path().join("locked.py");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("the file is locked");
    if fs::read(&locked).is_ok() {
        // Running as root: permissions do not apply, so the case cannot be built.
        return;
    }

    let output = check_in(tmp.path(), &["locked.py", "ok.py"]);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).expect("the file is unlocked");

    let out = stdout(&output);
    assert!(!out.contains("All checks passed!"), "stdout was: {out}");
    assert_eq!(out, "");
    assert!(
        stderr(&output).contains("error: Failed to read locked.py"),
        "stderr was: {}",
        stderr(&output)
    );
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn closed_stdout_ends_quietly_with_the_findings_exit_code() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    // Long names make the report larger than a pipe buffer, so the writer
    // is still writing when the reader goes away.
    for i in 0..1000 {
        let name = format!("{i:04}_{}.py", "x".repeat(100));
        write(tmp.path(), &name, "x = = 1\n");
    }

    let mut child = Command::new(env!("CARGO_BIN_EXE_knar"))
        .arg("check")
        .current_dir(tmp.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the knar binary runs");
    let stdout_pipe = child.stdout.take().expect("stdout is piped");
    let mut first = String::new();
    BufReader::new(stdout_pipe)
        .read_line(&mut first)
        .expect("one line is read");
    assert!(first.contains("SyntaxError"), "first line was: {first}");
    // The reader, with the pipe, is dropped here.

    let status = wait_within(&mut child, Duration::from_secs(10));
    let mut err = String::new();
    child
        .stderr
        .take()
        .expect("stderr is piped")
        .read_to_string(&mut err)
        .expect("stderr is read");
    assert_eq!(err, "", "stderr was: {err}");
    assert_eq!(status.code(), Some(1));
}
