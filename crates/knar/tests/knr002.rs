//! `knar check` and KNR002: the text and json report (the `[*]` marker, the fixable and
//! hidden-fix hints, the `fix` object and its applicability), `--fix`, `--unsafe-fixes`
//! and `--diff` with their summaries, the target version, and a file that mixes KNR001
//! and KNR002 chains.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};

const MESSAGE: &str = "Convert `isinstance` chain on `value` to `match`";
const KNR001_MESSAGE: &str = "Convert `if`/`elif` chain on `status` to `match`";

/// The line printed after the count when one finding is fixable.
const HINT: &str = "[*] 1 fixable with the `--fix` option.\n";
/// The same when one more finding has an unsafe fix.
const HINT_HIDDEN: &str = "[*] 1 fixable with the `--fix` option \
    (1 hidden fix can be enabled with the `--unsafe-fixes` option).\n";
/// The line printed when the only fixes are unsafe.
const NO_FIXES: &str = "No fixes available \
    (1 hidden fix can be enabled with the `--unsafe-fixes` option).\n";

/// Three arms (`if`, `elif`, `else`) on builtin types only: a safe fix. The `if` is at 2:5.
const SAFE_CHAIN: &str = "\
def classify(value):
    if isinstance(value, int):
        return 'int'
    elif isinstance(value, str):
        return 'str'
    else:
        return 'other'
";

const SAFE_CHAIN_FIXED: &str = "\
def classify(value):
    match value:
        case int():
            return 'int'
        case str():
            return 'str'
        case _:
            return 'other'
";

/// The first arm names `numbers.Number`, which is not a proven class: an unsafe fix. The
/// `if` is at 5:5.
const UNSAFE_CHAIN: &str = "\
import numbers


def classify(value):
    if isinstance(value, numbers.Number):
        return 'number'
    elif isinstance(value, str):
        return 'str'
    else:
        return 'other'
";

const UNSAFE_CHAIN_FIXED: &str = "\
import numbers


def classify(value):
    match value:
        case numbers.Number():
            return 'number'
        case str():
            return 'str'
        case _:
            return 'other'
";

/// A safe chain at 5:5 and an unsafe one at 14:5.
const BOTH: &str = "\
import numbers


def classify(value):
    if isinstance(value, int):
        return 'int'
    elif isinstance(value, str):
        return 'str'
    else:
        return 'other'


def describe(value):
    if isinstance(value, numbers.Number):
        return 'number'
    elif isinstance(value, str):
        return 'str'
    else:
        return 'other'
";

/// What `--fix` leaves: the safe chain converted, the unsafe one reported at 15:5.
const BOTH_FIXED_SAFE: &str = "\
import numbers


def classify(value):
    match value:
        case int():
            return 'int'
        case str():
            return 'str'
        case _:
            return 'other'


def describe(value):
    if isinstance(value, numbers.Number):
        return 'number'
    elif isinstance(value, str):
        return 'str'
    else:
        return 'other'
";

const BOTH_FIXED_ALL: &str = "\
import numbers


def classify(value):
    match value:
        case int():
            return 'int'
        case str():
            return 'str'
        case _:
            return 'other'


def describe(value):
    match value:
        case numbers.Number():
            return 'number'
        case str():
            return 'str'
        case _:
            return 'other'
";

/// The module assigns `isinstance`: the fix is display only. The `if` is at 5:5.
const REBOUND_ISINSTANCE: &str = "\
isinstance = isinstance


def classify(value):
    if isinstance(value, int):
        return 'int'
    elif isinstance(value, str):
        return 'str'
    else:
        return 'other'
";

/// A comment in the `if` header: reported, no fix. The `if` is at 2:5.
const COMMENT_IN_HEADER_CHAIN: &str = "\
def classify(value):
    if (isinstance(value, int)  # whole numbers
            or isinstance(value, float)):
        return 'number'
    elif isinstance(value, str):
        return 'str'
    else:
        return 'other'
";

/// A KNR001 chain, a KNR002 chain, a KNR002 chain in an arm of a KNR001 chain and a
/// KNR001 chain in an arm of a KNR002 chain, all safe.
const MIXED: &str = "\
def http(status):
    if status == 200:
        return 'ok'
    elif status == 404:
        return 'missing'
    else:
        return 'other'


def kind(value):
    if isinstance(value, int):
        return 'int'
    elif isinstance(value, (str, bytes)):
        return 'text'
    else:
        return 'other'


def status_of(status, value):
    if status == 1:
        if isinstance(value, int):
            return 'one-int'
        elif isinstance(value, str):
            return 'one-str'
        else:
            return 'one-other'
    elif status == 2:
        return 'two'
    else:
        return 'other'


def value_of(value, status):
    if isinstance(value, int):
        if status == 1:
            return 'int-one'
        elif status == 2:
            return 'int-two'
        else:
            return 'int-other'
    elif isinstance(value, str):
        return 'str'
    else:
        return 'other'
";

const MIXED_FIXED: &str = "\
def http(status):
    match status:
        case 200:
            return 'ok'
        case 404:
            return 'missing'
        case _:
            return 'other'


def kind(value):
    match value:
        case int():
            return 'int'
        case str() | bytes():
            return 'text'
        case _:
            return 'other'


def status_of(status, value):
    match status:
        case 1:
            match value:
                case int():
                    return 'one-int'
                case str():
                    return 'one-str'
                case _:
                    return 'one-other'
        case 2:
            return 'two'
        case _:
            return 'other'


def value_of(value, status):
    match value:
        case int():
            match status:
                case 1:
                    return 'int-one'
                case 2:
                    return 'int-two'
                case _:
                    return 'int-other'
        case str():
            return 'str'
        case _:
            return 'other'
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

/// Whether CPython compiles the file (a `SyntaxError` makes this false).
fn python_compiles(path: &Path) -> Result<(), String> {
    let output = Command::new("python3")
        .args([
            "-c",
            "import sys; compile(open(sys.argv[1]).read(), sys.argv[1], 'exec')",
        ])
        .arg(path)
        .output()
        .expect("python3 runs");
    if output.status.success() {
        Ok(())
    } else {
        Err(stderr(&output))
    }
}

fn assert_compiles(dir: &Path, relative: &str) {
    if let Err(err) = python_compiles(&dir.join(relative)) {
        panic!(
            "{relative} does not compile: {err}\n{}",
            read(dir, relative)
        );
    }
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

/// The lines of a one-file diff that start with `prefix`, without it.
fn diff_lines(out: &str, prefix: char) -> Vec<String> {
    out.lines()
        .skip(2)
        .filter_map(|line| line.strip_prefix(prefix))
        .map(str::to_string)
        .collect()
}

fn lines(text: &str) -> Vec<String> {
    text.lines().map(str::to_string).collect()
}

// Text

#[test]
fn text_reports_a_safe_chain_with_a_star_and_the_fixable_hint() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SAFE_CHAIN);

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        format!("a.py:2:5: KNR002 [*] {MESSAGE}\nFound 1 error.\n{HINT}"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn text_reports_an_unsafe_chain_without_a_star_and_names_the_hidden_fix() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", UNSAFE_CHAIN);

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        format!("a.py:5:5: KNR002 {MESSAGE}\nFound 1 error.\n{NO_FIXES}"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
    assert_eq!(read(tmp.path(), "a.py"), UNSAFE_CHAIN);
}

#[test]
fn text_with_unsafe_fixes_marks_the_unsafe_chain_and_prints_the_plain_hint() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", UNSAFE_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--unsafe-fixes"]);

    assert_eq!(
        stdout(&output),
        format!("a.py:5:5: KNR002 [*] {MESSAGE}\nFound 1 error.\n{HINT}"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
    // `--unsafe-fixes` alone writes nothing.
    assert_eq!(read(tmp.path(), "a.py"), UNSAFE_CHAIN);
}

#[test]
fn text_names_the_fixable_and_the_hidden_findings_of_one_file() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", BOTH);

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        format!(
            "a.py:5:5: KNR002 [*] {MESSAGE}\n\
             a.py:14:5: KNR002 {MESSAGE}\n\
             Found 2 errors.\n{HINT_HIDDEN}"
        ),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn text_with_unsafe_fixes_counts_both_chains_as_fixable() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", BOTH);

    let output = check_in(tmp.path(), &["a.py", "--unsafe-fixes"]);

    assert_eq!(
        stdout(&output),
        format!(
            "a.py:5:5: KNR002 [*] {MESSAGE}\n\
             a.py:14:5: KNR002 [*] {MESSAGE}\n\
             Found 2 errors.\n\
             [*] 2 fixable with the `--fix` option.\n"
        ),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn text_counts_the_hidden_fixes_of_every_file_in_the_plural() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SAFE_CHAIN);
    write(tmp.path(), "b.py", UNSAFE_CHAIN);
    write(tmp.path(), "c.py", UNSAFE_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "b.py", "c.py"]);

    assert_eq!(
        stdout(&output),
        format!(
            "a.py:2:5: KNR002 [*] {MESSAGE}\n\
             b.py:5:5: KNR002 {MESSAGE}\n\
             c.py:5:5: KNR002 {MESSAGE}\n\
             Found 3 errors.\n\
             [*] 1 fixable with the `--fix` option \
             (2 hidden fixes can be enabled with the `--unsafe-fixes` option).\n"
        ),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn text_does_not_mark_or_count_a_display_only_chain() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", REBOUND_ISINSTANCE);

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        format!("a.py:5:5: KNR002 {MESSAGE}\nFound 1 error.\n"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn text_does_not_mark_or_count_a_chain_with_a_comment_in_a_header() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", COMMENT_IN_HEADER_CHAIN);

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        format!("a.py:2:5: KNR002 {MESSAGE}\nFound 1 error.\n"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn text_reports_every_chain_of_a_file_that_mixes_both_rules() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", MIXED);

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        format!(
            "a.py:2:5: KNR001 [*] {KNR001_MESSAGE}\n\
             a.py:11:5: KNR002 [*] {MESSAGE}\n\
             a.py:20:5: KNR001 [*] {KNR001_MESSAGE}\n\
             a.py:21:9: KNR002 [*] {MESSAGE}\n\
             a.py:34:5: KNR002 [*] {MESSAGE}\n\
             a.py:35:9: KNR001 [*] {KNR001_MESSAGE}\n\
             Found 6 errors.\n\
             [*] 6 fixable with the `--fix` option.\n"
        ),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

// Target version

#[test]
fn target_version_py39_reports_nothing() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", BOTH);

    let output = check_in(tmp.path(), &["a.py", "--target-version", "py39"]);

    assert_clean(&output);
    // The same file is reported at the default target version.
    let default = check_in(tmp.path(), &["a.py"]);
    assert!(
        stdout(&default).contains("KNR002"),
        "stdout: {}",
        stdout(&default)
    );
}

#[test]
fn target_version_py310_reports() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SAFE_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--target-version", "py310"]);

    assert_eq!(
        stdout(&output),
        format!("a.py:2:5: KNR002 [*] {MESSAGE}\nFound 1 error.\n{HINT}")
    );
    assert_eq!(exit_code(&output), Some(1));
}

// Json

#[test]
fn json_reports_the_code_range_and_a_safe_fix_over_the_whole_statement() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SAFE_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--output-format", "json"]);

    assert_eq!(exit_code(&output), Some(1), "stderr: {}", stderr(&output));
    let items = json_array(&output);
    assert_eq!(items.len(), 1, "{items:?}");
    // The range is `if isinstance(value, int):`, 26 characters from column 5. The edit spans
    // the whole `if` statement, up to the end of the last `return`.
    let content = [
        "match value:",
        "        case int():",
        "            return 'int'",
        "        case str():",
        "            return 'str'",
        "        case _:",
        "            return 'other'",
    ]
    .join("\n");
    assert_eq!(
        items[0],
        json!({
            "code": "KNR002",
            "message": MESSAGE,
            "filename": "a.py",
            "location": {"row": 2, "column": 5},
            "end_location": {"row": 2, "column": 31},
            "fix": {
                "applicability": "safe",
                "message": "Convert to `match`",
                "edits": [{
                    "content": content,
                    "location": {"row": 2, "column": 5},
                    "end_location": {"row": 7, "column": 23},
                }],
            },
        })
    );
}

#[test]
fn json_fix_of_an_unsafe_chain_is_unsafe_and_covers_the_whole_statement() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", UNSAFE_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--output-format", "json"]);

    assert_eq!(exit_code(&output), Some(1), "stderr: {}", stderr(&output));
    let items = json_array(&output);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["code"], "KNR002");
    assert_eq!(items[0]["location"], json!({"row": 5, "column": 5}));
    let content = [
        "match value:",
        "        case numbers.Number():",
        "            return 'number'",
        "        case str():",
        "            return 'str'",
        "        case _:",
        "            return 'other'",
    ]
    .join("\n");
    assert_eq!(
        items[0]["fix"],
        json!({
            "applicability": "unsafe",
            "message": "Convert to `match`",
            "edits": [{
                "content": content,
                "location": {"row": 5, "column": 5},
                "end_location": {"row": 10, "column": 23},
            }],
        })
    );
}

#[test]
fn json_fix_of_an_unsafe_chain_is_unsafe_with_unsafe_fixes_too() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", UNSAFE_CHAIN);

    let output = check_in(
        tmp.path(),
        &["a.py", "--unsafe-fixes", "--output-format", "json"],
    );

    let items = json_array(&output);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["fix"]["applicability"], "unsafe");
}

#[test]
fn json_fix_is_display_only_when_the_module_rebinds_isinstance() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", REBOUND_ISINSTANCE);

    let output = check_in(tmp.path(), &["a.py", "--output-format", "json"]);

    assert_eq!(exit_code(&output), Some(1), "stderr: {}", stderr(&output));
    let items = json_array(&output);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["code"], "KNR002");
    assert_eq!(items[0]["fix"]["applicability"], "display-only");
    // The rewrite is attached and covers the whole statement.
    let edits = items[0]["fix"]["edits"]
        .as_array()
        .expect("the fix has edits");
    assert_eq!(edits.len(), 1, "{edits:?}");
    assert_eq!(edits[0]["location"], json!({"row": 5, "column": 5}));
    assert_eq!(edits[0]["end_location"], json!({"row": 10, "column": 23}));
    let content = edits[0]["content"].as_str().expect("the edit has content");
    assert!(
        content.starts_with("match value:\n        case int():\n"),
        "{content}"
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
    assert_eq!(items[0]["code"], "KNR002");
    assert_eq!(items[0]["fix"], Value::Null);
}

// --fix

#[test]
fn fix_converts_a_safe_chain_and_leaves_a_clean_report() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SAFE_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(read(tmp.path(), "a.py"), SAFE_CHAIN_FIXED);
    assert_eq!(
        stdout(&output),
        "Found 1 error (1 fixed, 0 remaining).\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
    assert_compiles(tmp.path(), "a.py");
}

#[test]
fn fix_alone_leaves_the_unsafe_chain_and_reports_it_with_the_hidden_hint() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", UNSAFE_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(read(tmp.path(), "a.py"), UNSAFE_CHAIN);
    assert_eq!(
        stdout(&output),
        format!("a.py:5:5: KNR002 {MESSAGE}\nFound 1 error.\n{NO_FIXES}"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn fix_alone_writes_the_safe_chain_and_keeps_the_unsafe_one() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", BOTH);

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(read(tmp.path(), "a.py"), BOTH_FIXED_SAFE);
    // The converted chain is one line longer: the unsafe one moves from 14 to 15.
    assert_eq!(
        stdout(&output),
        format!(
            "a.py:15:5: KNR002 {MESSAGE}\n\
             Found 2 errors (1 fixed, 1 remaining).\n{NO_FIXES}"
        ),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
    assert_compiles(tmp.path(), "a.py");
}

#[test]
fn fix_with_unsafe_fixes_converts_both_chains() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", BOTH);

    let output = check_in(tmp.path(), &["a.py", "--fix", "--unsafe-fixes"]);

    assert_eq!(read(tmp.path(), "a.py"), BOTH_FIXED_ALL);
    assert_eq!(
        stdout(&output),
        "Found 2 errors (2 fixed, 0 remaining).\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
    assert_compiles(tmp.path(), "a.py");
}

#[test]
fn fix_with_unsafe_fixes_converts_an_unsafe_chain_alone() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", UNSAFE_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--fix", "--unsafe-fixes"]);

    assert_eq!(read(tmp.path(), "a.py"), UNSAFE_CHAIN_FIXED);
    assert_eq!(
        stdout(&output),
        "Found 1 error (1 fixed, 0 remaining).\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
    assert_compiles(tmp.path(), "a.py");
}

#[test]
fn a_second_fix_with_unsafe_fixes_changes_nothing() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", BOTH);
    check_in(tmp.path(), &["a.py", "--fix", "--unsafe-fixes"]);
    let after_first = read(tmp.path(), "a.py");
    assert_eq!(after_first, BOTH_FIXED_ALL);

    let second = check_in(tmp.path(), &["a.py", "--fix", "--unsafe-fixes"]);

    assert_clean(&second);
    assert_eq!(read(tmp.path(), "a.py"), after_first);
    assert_clean(&check_in(tmp.path(), &["a.py"]));
}

#[test]
fn a_second_fix_after_a_safe_only_fix_changes_nothing() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", BOTH);
    check_in(tmp.path(), &["a.py", "--fix"]);

    let second = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(read(tmp.path(), "a.py"), BOTH_FIXED_SAFE);
    assert_eq!(
        stdout(&second),
        format!("a.py:15:5: KNR002 {MESSAGE}\nFound 1 error.\n{NO_FIXES}"),
        "stderr: {}",
        stderr(&second)
    );
    assert_eq!(exit_code(&second), Some(1));
}

#[test]
fn fix_leaves_a_display_only_chain_alone_and_prints_no_hint() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", REBOUND_ISINSTANCE);

    let output = check_in(tmp.path(), &["a.py", "--fix", "--unsafe-fixes"]);

    assert_eq!(read(tmp.path(), "a.py"), REBOUND_ISINSTANCE);
    assert_eq!(
        stdout(&output),
        format!("a.py:5:5: KNR002 {MESSAGE}\nFound 1 error.\n"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn fix_leaves_a_chain_without_a_fix_alone() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", COMMENT_IN_HEADER_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--fix", "--unsafe-fixes"]);

    assert_eq!(read(tmp.path(), "a.py"), COMMENT_IN_HEADER_CHAIN);
    assert_eq!(
        stdout(&output),
        format!("a.py:2:5: KNR002 {MESSAGE}\nFound 1 error.\n"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn fix_honours_the_target_version() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", BOTH);

    let output = check_in(
        tmp.path(),
        &[
            "a.py",
            "--fix",
            "--unsafe-fixes",
            "--target-version",
            "py39",
        ],
    );

    assert_clean(&output);
    assert_eq!(read(tmp.path(), "a.py"), BOTH);
    // Without the flag the same run converts both chains.
    let output = check_in(tmp.path(), &["a.py", "--fix", "--unsafe-fixes"]);
    assert_eq!(exit_code(&output), Some(0), "stderr: {}", stderr(&output));
    assert_eq!(read(tmp.path(), "a.py"), BOTH_FIXED_ALL);
}

// --diff

#[test]
fn diff_shows_the_safe_chain_only_and_names_the_additional_unsafe_fix() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", BOTH);

    let output = check_in(tmp.path(), &["a.py", "--diff"]);

    let out = stdout(&output);
    assert!(out.starts_with("--- a.py\n+++ a.py\n@@"), "stdout: {out:?}");
    assert_eq!(
        diff_lines(&out, '-'),
        lines(
            "    if isinstance(value, int):\n\
             \x20       return 'int'\n\
             \x20   elif isinstance(value, str):\n\
             \x20       return 'str'\n\
             \x20   else:\n\
             \x20       return 'other'"
        ),
        "stdout: {out}"
    );
    assert_eq!(
        diff_lines(&out, '+'),
        lines(
            "    match value:\n\
             \x20       case int():\n\
             \x20           return 'int'\n\
             \x20       case str():\n\
             \x20           return 'str'\n\
             \x20       case _:\n\
             \x20           return 'other'"
        ),
        "stdout: {out}"
    );
    assert!(!out.contains("numbers.Number()"), "stdout: {out}");
    assert_eq!(
        stderr(&output),
        "Would fix 1 error (1 additional fix available with `--unsafe-fixes`).\n"
    );
    assert_eq!(exit_code(&output), Some(1));
    assert_eq!(read(tmp.path(), "a.py"), BOTH);
}

#[test]
fn diff_with_unsafe_fixes_shows_both_chains_and_the_plain_summary() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", BOTH);

    let output = check_in(tmp.path(), &["a.py", "--diff", "--unsafe-fixes"]);

    let out = stdout(&output);
    assert!(out.starts_with("--- a.py\n+++ a.py\n@@"), "stdout: {out:?}");
    assert_eq!(diff_lines(&out, '-').len(), 12, "stdout: {out}");
    assert_eq!(diff_lines(&out, '+').len(), 14, "stdout: {out}");
    assert!(
        out.contains("+        case numbers.Number():\n"),
        "stdout: {out}"
    );
    assert!(out.contains("+    match value:\n"), "stdout: {out}");
    assert_eq!(stderr(&output), "Would fix 2 errors.\n");
    assert_eq!(exit_code(&output), Some(1));
    assert_eq!(read(tmp.path(), "a.py"), BOTH);
}

#[test]
fn diff_of_only_an_unsafe_chain_prints_nothing_says_so_and_exits_0() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", UNSAFE_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--diff"]);

    assert_eq!(stdout(&output), "");
    assert_eq!(
        stderr(&output),
        "No errors would be fixed (1 fix available with `--unsafe-fixes`).\n"
    );
    assert_eq!(exit_code(&output), Some(0));
    assert_eq!(read(tmp.path(), "a.py"), UNSAFE_CHAIN);
}

#[test]
fn diff_of_only_an_unsafe_chain_with_unsafe_fixes_shows_it() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", UNSAFE_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--diff", "--unsafe-fixes"]);

    let out = stdout(&output);
    assert!(out.starts_with("--- a.py\n+++ a.py\n@@"), "stdout: {out:?}");
    assert!(
        out.contains("+        case numbers.Number():\n"),
        "stdout: {out}"
    );
    assert_eq!(stderr(&output), "Would fix 1 error.\n");
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn diff_summary_uses_the_plural_for_several_hidden_fixes() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SAFE_CHAIN);
    write(tmp.path(), "b.py", UNSAFE_CHAIN);
    write(tmp.path(), "c.py", UNSAFE_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "b.py", "c.py", "--diff"]);

    assert!(
        stdout(&output).starts_with("--- a.py\n+++ a.py\n@@"),
        "stdout: {}",
        stdout(&output)
    );
    assert!(!stdout(&output).contains("b.py"), "{}", stdout(&output));
    assert_eq!(
        stderr(&output),
        "Would fix 1 error (2 additional fixes available with `--unsafe-fixes`).\n"
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn diff_summary_uses_the_plural_for_the_fixed_errors_and_the_singular_for_the_hidden_one() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SAFE_CHAIN);
    write(tmp.path(), "b.py", SAFE_CHAIN);
    write(tmp.path(), "c.py", UNSAFE_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "b.py", "c.py", "--diff"]);

    assert_eq!(
        stderr(&output),
        "Would fix 2 errors (1 additional fix available with `--unsafe-fixes`).\n"
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn diff_with_nothing_fixed_uses_the_plural_for_several_hidden_fixes() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "b.py", UNSAFE_CHAIN);
    write(tmp.path(), "c.py", UNSAFE_CHAIN);

    let output = check_in(tmp.path(), &["b.py", "c.py", "--diff"]);

    assert_eq!(stdout(&output), "");
    assert_eq!(
        stderr(&output),
        "No errors would be fixed (2 fixes available with `--unsafe-fixes`).\n"
    );
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn diff_with_fix_prints_the_same_summary_and_writes_nothing() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", BOTH);

    let output = check_in(tmp.path(), &["a.py", "--diff", "--fix"]);

    assert!(
        stdout(&output).starts_with("--- a.py\n+++ a.py\n@@"),
        "stdout: {}",
        stdout(&output)
    );
    assert_eq!(
        stderr(&output),
        "Would fix 1 error (1 additional fix available with `--unsafe-fixes`).\n"
    );
    assert_eq!(exit_code(&output), Some(1));
    assert_eq!(read(tmp.path(), "a.py"), BOTH);
}

#[test]
fn diff_of_a_safe_chain_alone_keeps_the_plain_summary() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", SAFE_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--diff"]);

    assert_eq!(stderr(&output), "Would fix 1 error.\n");
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn diff_of_a_display_only_chain_prints_nothing_and_does_not_mention_unsafe_fixes() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", REBOUND_ISINSTANCE);

    let output = check_in(tmp.path(), &["a.py", "--diff"]);

    assert_eq!(stdout(&output), "");
    assert_eq!(stderr(&output), "");
    assert_eq!(exit_code(&output), Some(0));
    // The chain is reported all the same.
    let plain = check_in(tmp.path(), &["a.py"]);
    assert!(
        stdout(&plain).contains("KNR002"),
        "stdout: {}",
        stdout(&plain)
    );
}

// KNR001 and KNR002 in one file

#[test]
fn fix_converts_every_chain_of_a_file_that_mixes_both_rules() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", MIXED);
    assert_compiles(tmp.path(), "a.py");

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(read(tmp.path(), "a.py"), MIXED_FIXED);
    assert_eq!(
        stdout(&output),
        "Found 6 errors (6 fixed, 0 remaining).\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
    assert_compiles(tmp.path(), "a.py");
}

#[test]
fn a_second_fix_and_a_plain_check_report_nothing_after_the_mixed_file_is_fixed() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", MIXED);
    check_in(tmp.path(), &["a.py", "--fix"]);
    let after_first = read(tmp.path(), "a.py");
    assert_eq!(after_first, MIXED_FIXED);

    let second = check_in(tmp.path(), &["a.py", "--fix"]);
    assert_clean(&second);
    assert_eq!(read(tmp.path(), "a.py"), after_first);

    let plain = check_in(tmp.path(), &["a.py"]);
    assert_clean(&plain);
}

#[test]
fn fix_with_unsafe_fixes_settles_the_mixed_file_the_same_way() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", MIXED);

    let output = check_in(tmp.path(), &["a.py", "--fix", "--unsafe-fixes"]);

    assert_eq!(read(tmp.path(), "a.py"), MIXED_FIXED);
    assert_eq!(
        stdout(&output),
        "Found 6 errors (6 fixed, 0 remaining).\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
}

// Partial chains: the first arms are `isinstance` checks and a later one is not

/// `Foo` is imported, so it may not be a class: the first two arms get an unsafe fix. The
/// third arm compares `value`, so it goes under `case _:`. The `if` is at 5:5.
const PARTIAL_UNSAFE_CHAIN: &str = "\
from m import Foo


def classify(value):
    if isinstance(value, int):
        return \"int\"
    elif isinstance(value, Foo):
        return \"foo\"
    elif value is None:
        return \"none\"
";

const PARTIAL_UNSAFE_CHAIN_FIXED: &str = "\
from m import Foo


def classify(value):
    match value:
        case int():
            return \"int\"
        case Foo():
            return \"foo\"
        case _:
            if value is None:
                return \"none\"
";

#[test]
fn fix_alone_leaves_a_partial_chain_whose_prefix_names_an_imported_class() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", PARTIAL_UNSAFE_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--fix", "--target-version", "py310"]);

    assert_eq!(read(tmp.path(), "a.py"), PARTIAL_UNSAFE_CHAIN);
    let out = stdout(&output);
    assert!(out.starts_with("a.py:5:5: KNR002 "), "stdout: {out}");
    assert!(!out.contains("[*]"), "stdout: {out}");
    assert!(
        out.ends_with(&format!("Found 1 error.\n{NO_FIXES}")),
        "stdout: {out}"
    );
    assert_eq!(exit_code(&output), Some(1), "stderr: {}", stderr(&output));
}

#[test]
fn fix_with_unsafe_fixes_converts_the_prefix_and_nests_the_rest_under_case_underscore() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", PARTIAL_UNSAFE_CHAIN);

    let output = check_in(
        tmp.path(),
        &[
            "a.py",
            "--fix",
            "--unsafe-fixes",
            "--target-version",
            "py310",
        ],
    );

    assert_eq!(
        read(tmp.path(), "a.py"),
        PARTIAL_UNSAFE_CHAIN_FIXED,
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
    assert_compiles(tmp.path(), "a.py");
}

#[test]
fn a_second_fix_with_unsafe_fixes_of_a_partial_chain_changes_nothing() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", PARTIAL_UNSAFE_CHAIN);
    let args = [
        "a.py",
        "--fix",
        "--unsafe-fixes",
        "--target-version",
        "py310",
    ];
    check_in(tmp.path(), &args);
    let after_first = read(tmp.path(), "a.py");
    assert_eq!(after_first, PARTIAL_UNSAFE_CHAIN_FIXED);

    let second = check_in(tmp.path(), &args);

    assert_clean(&second);
    assert_eq!(read(tmp.path(), "a.py"), after_first);
}

#[test]
fn a_partial_chain_is_not_reported_below_python_3_10() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", PARTIAL_UNSAFE_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--target-version", "py39"]);

    assert_clean(&output);
}
