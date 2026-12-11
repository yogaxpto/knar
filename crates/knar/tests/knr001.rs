//! `knar check` and KNR001: the text and json report (the `[*]` marker, the fixable hint
//! and the `fix` object), the target version flag and the `requires-python` fallback,
//! and the config errors.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};

const MESSAGE: &str = "Convert `if`/`elif` chain on `status` to `match`";
/// The message on a target below 3.10, where the fix is a dict dispatch.
const DISPATCH_MESSAGE: &str = "Convert `if`/`elif` chain on `status` to a dict dispatch";

/// Three arms (`if`, `elif`, `elif`) comparing `status`, at the top level.
const CHAIN: &str = "\
if status == 200:
    pass
elif status == 404:
    pass
elif status == 500:
    pass
";

/// Three arms (`if`, `elif`, `else`), inside a function.
const INDENTED_CHAIN: &str = "\
def handle(status):
    if status == 200:
        return 1
    elif status == 404:
        return 2
    else:
        return 3
";

/// Three `==` literal keys, literal returns and a literal `else`: Ruff's SIM116 reports it,
/// so knar leaves it alone on a target below 3.10.
const SIM116_CHAIN: &str = "\
def handle(status):
    if status == 200:
        return 1
    elif status == 404:
        return 2
    elif status == 500:
        return 3
    else:
        return 4
";

/// Two arms: too short to report.
const TWO_ARMS: &str = "\
if status == 200:
    pass
elif status == 404:
    pass
";

/// `1` is compared twice.
const DUPLICATE_CHAIN: &str = "\
if status == 1:
    pass
elif status == 2:
    pass
elif status == 1:
    pass
";

/// A chain whose `if` header holds a comment before its colon: reported, no fix.
const COMMENT_IN_HEADER_CHAIN: &str = "\
if (status == 1  # one
        or status == 2):
    pass
elif status == 3:
    pass
elif status == 4:
    pass
";

/// A fixable chain at line 1 and a duplicate chain (display only) at line 8.
const FIXABLE_THEN_DUPLICATE: &str = "\
if status == 200:
    pass
elif status == 404:
    pass
elif status == 500:
    pass

if other == 1:
    pass
elif other == 2:
    pass
elif other == 1:
    pass
";

/// The line printed after the count when one finding is fixable.
const HINT: &str = "[*] 1 fixable with the `--fix` option.\n";

/// The `match` text `CHAIN` is rewritten to (no trailing newline: the edit ends at the
/// last `pass`).
const CHAIN_AS_MATCH: &str = "\
match status:
    case 200:
        pass
    case 404:
        pass
    case 500:
        pass";

/// The line printed when the only fixes are unsafe.
const NO_FIXES: &str = "No fixes available \
    (1 hidden fix can be enabled with the `--unsafe-fixes` option).\n";

/// Three arms of one call each, no `else`, at the top level: a dict dispatch on 3.8 and
/// 3.9.
const DISPATCH_CHAIN: &str = "\
if status == 200:
    handle_ok()
elif status == 404:
    handle_missing()
elif status == 500:
    retry()
";

/// The dispatch `DISPATCH_CHAIN` is rewritten to (the edit ends at the last `retry()`).
const DISPATCH_CHAIN_AS_DISPATCH: &str = "\
{
    500: lambda: retry(),
    404: lambda: handle_missing(),
    200: lambda: handle_ok(),
}.get(status, lambda: None)()";

/// The last arm holds two statements: no dispatch can be built.
const TWO_STATEMENT_ARM_CHAIN: &str = "\
if status == 200:
    handle_ok()
elif status == 404:
    handle_missing()
elif status == 500:
    log()
    retry()
";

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

fn read(dir: &Path, relative: &str) -> String {
    fs::read_to_string(dir.join(relative)).expect("the file is read")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn exit_code(output: &Output) -> Option<i32> {
    output.status.code()
}

fn json_array(output: &Output) -> Vec<Value> {
    let value: Value = serde_json::from_slice(&output.stdout).expect("stdout is valid JSON");
    match value {
        Value::Array(items) => items,
        other => panic!("expected a JSON array, got {other}"),
    }
}

fn pyproject(requires_python: &str) -> String {
    format!("[project]\nname = \"demo\"\nrequires-python = \"{requires_python}\"\n")
}

/// Asserts the run reported exactly one fixable KNR001 finding at `location`, with the
/// `[*]` marker and the hint line, and exited 1.
fn assert_reported(output: &Output, location: &str) {
    assert_eq!(
        stdout(output),
        format!("{location}: KNR001 [*] {MESSAGE}\nFound 1 error.\n{HINT}"),
        "stderr: {}",
        stderr(output)
    );
    assert_eq!(exit_code(output), Some(1));
}

/// Asserts the run reported exactly one finding at `location` with the dict dispatch
/// message, unmarked, with the hidden-fix hint, and exited 1.
fn assert_dispatch_reported(output: &Output, location: &str) {
    assert_eq!(
        stdout(output),
        format!("{location}: KNR001 {DISPATCH_MESSAGE}\nFound 1 error.\n{NO_FIXES}"),
        "stderr: {}",
        stderr(output)
    );
    assert_eq!(exit_code(output), Some(1));
}

fn assert_clean(output: &Output) {
    assert_eq!(
        stdout(output),
        "All checks passed!\n",
        "stderr: {}",
        stderr(output)
    );
    assert_eq!(exit_code(output), Some(0));
}

// Text and json

#[test]
fn text_reports_a_chain_at_the_top_level() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["a.py"]);

    assert_reported(&output, "a.py:1:1");
}

#[test]
fn text_reports_an_indented_chain_at_its_if_keyword() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", INDENTED_CHAIN);

    let output = check_in(tmp.path(), &["a.py"]);

    assert_reported(&output, "a.py:2:5");
}

#[test]
fn text_marks_the_safe_chain_with_a_star_after_the_code() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        format!("a.py:1:1: KNR001 [*] {MESSAGE}\nFound 1 error.\n{HINT}"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn text_prints_the_fixable_hint_after_the_count() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output).lines().last(),
        Some("[*] 1 fixable with the `--fix` option.")
    );
}

#[test]
fn text_hint_counts_the_fixable_findings_of_every_file() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);
    write(tmp.path(), "b.py", INDENTED_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "b.py"]);

    assert_eq!(
        stdout(&output),
        format!(
            "a.py:1:1: KNR001 [*] {MESSAGE}\n\
             b.py:2:5: KNR001 [*] {MESSAGE}\n\
             Found 2 errors.\n\
             [*] 2 fixable with the `--fix` option.\n"
        ),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn text_hint_counts_only_the_findings_that_have_a_safe_fix() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", FIXABLE_THEN_DUPLICATE);

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        format!(
            "a.py:1:1: KNR001 [*] Convert `if`/`elif` chain on `status` to `match`\n\
             a.py:8:1: KNR001 Convert `if`/`elif` chain on `other` to `match`; \
             `1` is compared more than once\n\
             Found 2 errors.\n{HINT}"
        ),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn text_does_not_mark_a_chain_with_a_comment_in_a_header() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", COMMENT_IN_HEADER_CHAIN);

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        format!("a.py:1:1: KNR001 {MESSAGE}\nFound 1 error.\n"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn text_does_not_mark_a_duplicate_chain_and_prints_no_hint() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", DUPLICATE_CHAIN);

    let output = check_in(tmp.path(), &["a.py"]);

    let out = stdout(&output);
    assert!(!out.contains("[*]"), "stdout: {out}");
    assert!(!out.contains("fixable"), "stdout: {out}");
}

#[test]
fn check_without_fix_does_not_write_the_file() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(exit_code(&output), Some(1));
    assert_eq!(
        fs::read_to_string(tmp.path().join("a.py")).expect("the file is read"),
        CHAIN
    );
}

#[test]
fn json_reports_the_code_message_range_and_a_safe_fix_over_the_whole_statement() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--output-format", "json"]);

    assert_eq!(exit_code(&output), Some(1), "stderr: {}", stderr(&output));
    let items = json_array(&output);
    assert_eq!(items.len(), 1, "{items:?}");
    // The range is `if status == 200:`: 17 characters, the end just after the colon.
    // The edit spans the whole `if` statement: from 1:1 to the end of the last `pass`.
    assert_eq!(
        items[0],
        json!({
            "code": "KNR001",
            "message": MESSAGE,
            "filename": "a.py",
            "location": {"row": 1, "column": 1},
            "end_location": {"row": 1, "column": 18},
            "fix": {
                "applicability": "safe",
                "message": "Convert to `match`",
                "edits": [{
                    "content": CHAIN_AS_MATCH,
                    "location": {"row": 1, "column": 1},
                    "end_location": {"row": 6, "column": 9},
                }],
            },
        })
    );
}

#[test]
fn json_range_of_an_indented_chain_ends_after_the_first_colon() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", INDENTED_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--output-format", "json"]);

    assert_eq!(exit_code(&output), Some(1), "stderr: {}", stderr(&output));
    let items = json_array(&output);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["code"], "KNR001");
    assert_eq!(items[0]["location"], json!({"row": 2, "column": 5}));
    assert_eq!(items[0]["end_location"], json!({"row": 2, "column": 22}));
}

#[test]
fn json_fix_edit_of_an_indented_chain_starts_at_the_if_and_keeps_the_indentation() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", INDENTED_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--output-format", "json"]);

    let items = json_array(&output);
    assert_eq!(items.len(), 1, "{items:?}");
    let content = [
        "match status:",
        "        case 200:",
        "            return 1",
        "        case 404:",
        "            return 2",
        "        case _:",
        "            return 3",
    ]
    .join("\n");
    assert_eq!(
        items[0]["fix"],
        json!({
            "applicability": "safe",
            "message": "Convert to `match`",
            "edits": [{
                "content": content,
                "location": {"row": 2, "column": 5},
                "end_location": {"row": 7, "column": 17},
            }],
        })
    );
}

#[test]
fn json_fix_of_a_duplicate_chain_is_display_only_and_carries_the_rewrite() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", DUPLICATE_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--output-format", "json"]);

    assert_eq!(exit_code(&output), Some(1), "stderr: {}", stderr(&output));
    let items = json_array(&output);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(
        items[0]["fix"],
        json!({
            "applicability": "display-only",
            "message": "Convert to `match`",
            "edits": [{
                "content": "match status:\n    case 1:\n        pass\n    case 2:\n        pass\n    case 1:\n        pass",
                "location": {"row": 1, "column": 1},
                "end_location": {"row": 6, "column": 9},
            }],
        })
    );
}

#[test]
fn json_fix_is_null_for_a_chain_with_a_comment_in_a_header() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", COMMENT_IN_HEADER_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--output-format", "json"]);

    assert_eq!(exit_code(&output), Some(1), "stderr: {}", stderr(&output));
    let items = json_array(&output);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["code"], "KNR001");
    assert_eq!(items[0]["fix"], Value::Null);
}

#[test]
fn a_two_arm_chain_is_not_reported() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", TWO_ARMS);

    let output = check_in(tmp.path(), &["a.py"]);

    assert_clean(&output);
}

#[test]
fn a_duplicate_literal_chain_prints_the_duplicate_message() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", DUPLICATE_CHAIN);

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        "a.py:1:1: KNR001 Convert `if`/`elif` chain on `status` to `match`; \
         `1` is compared more than once\nFound 1 error.\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

// Target version flag

#[test]
fn target_version_py39_does_not_report_a_chain_of_pass_arms() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--target-version", "py39"]);

    assert_clean(&output);
}

#[test]
fn target_version_py39_reports_a_dict_dispatch() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", DISPATCH_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--target-version", "py39"]);

    assert_dispatch_reported(&output, "a.py:1:1");
    assert_eq!(
        fs::read_to_string(tmp.path().join("a.py")).expect("the file is read"),
        DISPATCH_CHAIN
    );
}

#[test]
fn target_version_py38_reports_a_dict_dispatch() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", DISPATCH_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--target-version", "py38"]);

    assert_dispatch_reported(&output, "a.py:1:1");
}

#[test]
fn target_version_py37_does_not_report_a_dispatchable_chain() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", DISPATCH_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--target-version", "py37"]);

    assert_clean(&output);
}

#[test]
fn target_version_py39_marks_the_dispatch_with_unsafe_fixes_enabled() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", DISPATCH_CHAIN);

    let output = check_in(
        tmp.path(),
        &["a.py", "--target-version", "py39", "--unsafe-fixes"],
    );

    assert_eq!(
        stdout(&output),
        format!("a.py:1:1: KNR001 [*] {DISPATCH_MESSAGE}\nFound 1 error.\n{HINT}"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
    // `--unsafe-fixes` alone writes nothing.
    assert_eq!(
        fs::read_to_string(tmp.path().join("a.py")).expect("the file is read"),
        DISPATCH_CHAIN
    );
}

#[test]
fn target_version_py39_does_not_report_a_chain_with_a_two_statement_arm() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", TWO_STATEMENT_ARM_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--target-version", "py39"]);

    assert_clean(&output);
}

#[test]
fn target_version_py39_does_not_report_a_chain_that_returns_literals() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SIM116_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--target-version", "py39"]);

    assert_clean(&output);
}

#[test]
fn target_version_py310_prints_the_match_message_and_no_dict_dispatch() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", DISPATCH_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--target-version", "py310"]);

    assert_reported(&output, "a.py:1:1");
    assert!(
        !stdout(&output).contains("dict dispatch"),
        "stdout: {}",
        stdout(&output)
    );
}

#[test]
fn json_on_py39_reports_the_dispatch_message_and_an_unsafe_fix() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", DISPATCH_CHAIN);

    let output = check_in(
        tmp.path(),
        &[
            "a.py",
            "--target-version",
            "py39",
            "--output-format",
            "json",
        ],
    );

    assert_eq!(exit_code(&output), Some(1), "stderr: {}", stderr(&output));
    let items = json_array(&output);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["code"], "KNR001");
    assert_eq!(items[0]["message"], DISPATCH_MESSAGE);
    assert_eq!(items[0]["location"], json!({"row": 1, "column": 1}));
    assert_eq!(items[0]["end_location"], json!({"row": 1, "column": 18}));
    // The edit spans the whole `if` statement: from 1:1 to the end of `retry()`.
    assert_eq!(items[0]["fix"]["applicability"], "unsafe");
    assert_eq!(
        items[0]["fix"]["edits"],
        json!([{
            "content": DISPATCH_CHAIN_AS_DISPATCH,
            "location": {"row": 1, "column": 1},
            "end_location": {"row": 6, "column": 12},
        }])
    );
}

#[test]
fn target_version_py37_is_accepted_and_does_not_report() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--target-version", "py37"]);

    assert_clean(&output);
}

#[test]
fn target_version_py310_reports() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--target-version", "py310"]);

    assert_reported(&output, "a.py:1:1");
}

#[test]
fn target_version_py314_reports() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--target-version", "py314"]);

    assert_reported(&output, "a.py:1:1");
}

#[test]
fn target_version_below_the_supported_range_is_a_usage_error() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--target-version", "py27"]);

    assert_eq!(exit_code(&output), Some(2));
    assert_eq!(stdout(&output), "");
    assert!(
        stderr(&output).contains("py27"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn target_version_above_the_supported_range_is_a_usage_error() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--target-version", "py315"]);

    assert_eq!(exit_code(&output), Some(2));
    assert_eq!(stdout(&output), "");
    assert!(
        stderr(&output).contains("py315"),
        "stderr: {}",
        stderr(&output)
    );
}

// requires-python fallback

#[test]
fn no_pyproject_uses_the_default_target_version() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "sub/a.py", CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_reported(&output, "sub/a.py:1:1");
}

#[test]
fn requires_python_below_310_in_a_parent_directory_reports_the_dispatch() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject(">=3.9"));
    write(tmp.path(), "sub/a.py", DISPATCH_CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_dispatch_reported(&output, "sub/a.py:1:1");
}

#[test]
fn requires_python_with_a_space_after_the_operator_reports_from_312() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject(">= 3.12"));
    write(tmp.path(), "sub/a.py", CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_reported(&output, "sub/a.py:1:1");
}

#[test]
fn a_nearer_pyproject_beats_a_parent_one() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject(">=3.9"));
    write(tmp.path(), "sub/pyproject.toml", &pyproject(">=3.11"));
    write(tmp.path(), "sub/a.py", CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_reported(&output, "sub/a.py:1:1");
}

#[test]
fn a_nearer_pyproject_without_requires_python_ends_the_search_and_uses_the_default() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject(">=3.9"));
    write(
        tmp.path(),
        "sub/pyproject.toml",
        "[project]\nname = \"demo\"\n",
    );
    write(tmp.path(), "sub/a.py", CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_reported(&output, "sub/a.py:1:1");
}

#[test]
fn each_directory_uses_its_own_requires_python() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "old/pyproject.toml", &pyproject(">=3.9"));
    write(tmp.path(), "old/a.py", DISPATCH_CHAIN);
    write(tmp.path(), "new/pyproject.toml", &pyproject(">=3.12"));
    write(tmp.path(), "new/a.py", DISPATCH_CHAIN);

    let output = check_in(tmp.path(), &["."]);

    let out = stdout(&output);
    assert!(
        out.contains(&format!("new/a.py:1:1: KNR001 [*] {MESSAGE}\n")),
        "stdout: {out}"
    );
    assert!(
        out.contains(&format!("old/a.py:1:1: KNR001 {DISPATCH_MESSAGE}\n")),
        "stdout: {out}"
    );
    assert!(out.contains("Found 2 errors.\n"), "stdout: {out}");
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn the_flag_overrides_the_pyproject() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject(">=3.9"));
    write(tmp.path(), "sub/a.py", CHAIN);

    let output = check_in(tmp.path(), &[".", "--target-version", "py311"]);

    assert_reported(&output, "sub/a.py:1:1");
}

#[test]
fn the_flag_below_310_overrides_a_newer_pyproject() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject(">=3.12"));
    write(tmp.path(), "sub/a.py", DISPATCH_CHAIN);

    let output = check_in(tmp.path(), &[".", "--target-version", "py39"]);

    assert_dispatch_reported(&output, "sub/a.py:1:1");
}

#[test]
fn the_flag_below_38_overrides_a_newer_pyproject() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject(">=3.9"));
    write(tmp.path(), "sub/a.py", DISPATCH_CHAIN);

    let output = check_in(tmp.path(), &[".", "--target-version", "py37"]);

    assert_clean(&output);
}

#[test]
fn the_flag_above_a_pyproject_below_310_switches_to_the_match() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject(">=3.8"));
    write(tmp.path(), "sub/a.py", DISPATCH_CHAIN);

    let output = check_in(tmp.path(), &[".", "--target-version", "py311"]);

    assert_reported(&output, "sub/a.py:1:1");
}

// requires-python without a lower bound

#[test]
fn requires_python_below_310_reports_the_dispatch() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject("<3.10"));
    write(tmp.path(), "a.py", DISPATCH_CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_dispatch_reported(&output, "a.py:1:1");
}

#[test]
fn requires_python_up_to_39_reports_the_dispatch() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject("<=3.9"));
    write(tmp.path(), "a.py", DISPATCH_CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_dispatch_reported(&output, "a.py:1:1");
}

#[test]
fn requires_python_up_to_38_reports_the_dispatch() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject("<=3.8"));
    write(tmp.path(), "a.py", DISPATCH_CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_dispatch_reported(&output, "a.py:1:1");
}

#[test]
fn requires_python_below_38_does_not_report() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject("<3.8"));
    write(tmp.path(), "a.py", DISPATCH_CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_clean(&output);
}

#[test]
fn requires_python_excluding_310_below_311_reports_the_dispatch() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject("!=3.10.*, <3.11"));
    write(tmp.path(), "a.py", DISPATCH_CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_dispatch_reported(&output, "a.py:1:1");
}

#[test]
fn requires_python_from_38_reports_the_dispatch() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject(">=3.8"));
    write(tmp.path(), "a.py", DISPATCH_CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_dispatch_reported(&output, "a.py:1:1");
}

#[test]
fn requires_python_from_39_reports_the_dispatch() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject(">=3.9"));
    write(tmp.path(), "a.py", DISPATCH_CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_dispatch_reported(&output, "a.py:1:1");
}

#[test]
fn requires_python_from_37_does_not_report() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject(">=3.7"));
    write(tmp.path(), "a.py", DISPATCH_CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_clean(&output);
}

#[test]
fn requires_python_from_310_prints_the_match_message() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject(">=3.10"));
    write(tmp.path(), "a.py", DISPATCH_CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_reported(&output, "a.py:1:1");
}

#[test]
fn requires_python_below_4_still_reports() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject("<4"));
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_reported(&output, "a.py:1:1");
}

#[test]
fn requires_python_excluding_310_only_still_reports() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject("!=3.10.*"));
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_reported(&output, "a.py:1:1");
}

#[test]
fn requires_python_below_3101_still_reports() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject("<3.10.1"));
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_reported(&output, "a.py:1:1");
}

// Config errors

#[test]
fn an_invalid_toml_pyproject_is_an_error_naming_the_file() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "bad/pyproject.toml", "[project\nname = \n");
    write(tmp.path(), "bad/a.py", CHAIN);
    write(tmp.path(), "good/a.py", CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_eq!(exit_code(&output), Some(2), "stdout: {}", stdout(&output));
    let err = stderr(&output);
    let line = err
        .lines()
        .find(|line| line.contains("pyproject.toml"))
        .unwrap_or_else(|| panic!("no stderr line names the pyproject: {err}"));
    assert!(line.starts_with("error: "), "line: {line}");
    assert!(line.contains("bad/pyproject.toml"), "line: {line}");
}

#[test]
fn an_invalid_requires_python_is_an_error_naming_the_file() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "bad/pyproject.toml", &pyproject("3.10"));
    write(tmp.path(), "bad/a.py", CHAIN);
    write(tmp.path(), "good/a.py", CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_eq!(exit_code(&output), Some(2), "stdout: {}", stdout(&output));
    let err = stderr(&output);
    let line = err
        .lines()
        .find(|line| line.contains("pyproject.toml"))
        .unwrap_or_else(|| panic!("no stderr line names the pyproject: {err}"));
    assert!(line.starts_with("error: "), "line: {line}");
    assert!(line.contains("bad/pyproject.toml"), "line: {line}");
    assert!(line.contains("3.10"), "line: {line}");
}

#[test]
fn a_config_error_skips_that_directory_but_lints_a_sibling() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "bad/pyproject.toml", "[project\nname = \n");
    write(tmp.path(), "bad/a.py", CHAIN);
    write(tmp.path(), "good/a.py", CHAIN);

    let output = check_in(tmp.path(), &["."]);

    let out = stdout(&output);
    assert!(
        out.contains(&format!("good/a.py:1:1: KNR001 [*] {MESSAGE}\n")),
        "stdout: {out}"
    );
    assert!(!out.contains("bad/a.py"), "stdout: {out}");
    assert_eq!(exit_code(&output), Some(2));
}

#[test]
fn a_config_error_on_an_explicit_file_prints_no_finding_and_exits_2() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", "[project\nname = \n");
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(exit_code(&output), Some(2));
    assert!(
        stderr(&output).starts_with("error: "),
        "stderr: {}",
        stderr(&output)
    );
    assert!(
        !stdout(&output).contains("KNR001"),
        "stdout: {}",
        stdout(&output)
    );
    assert!(
        !stdout(&output).contains("All checks passed!"),
        "stdout: {}",
        stdout(&output)
    );
}

#[test]
fn the_flag_means_requires_python_is_not_read() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", &pyproject("banana"));
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--target-version", "py310"]);

    assert_reported(&output, "a.py:1:1");
    assert_eq!(stderr(&output), "");
}

#[test]
fn a_malformed_pyproject_is_a_config_error_even_with_the_flag() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pyproject.toml", "[project\nname = \n");
    write(tmp.path(), "a.py", CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--target-version", "py310"]);

    assert_eq!(exit_code(&output), Some(2), "stdout: {}", stdout(&output));
    let err = stderr(&output);
    assert!(err.starts_with("error: "), "stderr: {err}");
    assert!(
        err.contains("pyproject.toml: Invalid TOML"),
        "stderr: {err}"
    );
    assert!(
        !stdout(&output).contains("KNR001"),
        "stdout: {}",
        stdout(&output)
    );
}

// Partial chains: the first arms fit a `match`, a later one does not

/// Three arms and an `else`: the first two compare `x` with a literal, the third calls
/// `other(x)`, which no `case` can hold.
const PARTIAL_CHAIN: &str = "\
def handle(x):
    if x == 1:
        return \"one\"
    elif x == 2:
        return \"two\"
    elif other(x):
        return \"other\"
    else:
        return \"else\"
";

/// The prefix is two `case` arms, the rest of the chain, `elif` turned into `if`, sits
/// under `case _:`.
const PARTIAL_CHAIN_FIXED: &str = "\
def handle(x):
    match x:
        case 1:
            return \"one\"
        case 2:
            return \"two\"
        case _:
            if other(x):
                return \"other\"
            else:
                return \"else\"
";

#[test]
fn fix_converts_the_prefix_of_a_partial_chain_and_nests_the_rest_under_case_underscore() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", PARTIAL_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--fix", "--target-version", "py310"]);

    assert_eq!(
        read(tmp.path(), "a.py"),
        PARTIAL_CHAIN_FIXED,
        "stdout: {}\nstderr: {}",
        stdout(&output),
        stderr(&output)
    );
    assert_eq!(
        stdout(&output),
        "Found 1 error (1 fixed, 0 remaining).\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn a_second_fix_of_a_partial_chain_changes_nothing() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", PARTIAL_CHAIN);
    check_in(tmp.path(), &["a.py", "--fix", "--target-version", "py310"]);
    let after_first = read(tmp.path(), "a.py");
    assert_eq!(after_first, PARTIAL_CHAIN_FIXED);

    let second = check_in(tmp.path(), &["a.py", "--fix", "--target-version", "py310"]);

    assert_clean(&second);
    assert_eq!(read(tmp.path(), "a.py"), after_first);
}

#[test]
fn a_partial_chain_is_not_reported_below_python_3_10() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", PARTIAL_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--target-version", "py39"]);

    assert!(
        !stdout(&output).contains("KNR001"),
        "stdout: {}",
        stdout(&output)
    );
    assert_clean(&output);
}
