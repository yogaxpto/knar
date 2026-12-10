//! Suppression comments through the CLI: `# noqa`, `# knar: ignore[...]` and the file-level
//! `# knar: noqa`, seen in the text and json output, `--fix`, `--diff` and the exit codes.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

/// The finding line of a KNR001 chain on `status` that starts at row 1.
const STATUS_FINDING: &str =
    "a.py:1:1: KNR001 [*] Convert `if`/`elif` chain on `status` to `match`\n";

/// The finding line of the `other` chain of `TWO_CHAINS`, which starts at row 8.
const OTHER_FINDING: &str =
    "a.py:8:1: KNR001 [*] Convert `if`/`elif` chain on `other` to `match`\n";

/// The finding line of the `isinstance` chain of `MIXED_CHAINS`, which starts at row 9.
const ISINSTANCE_FINDING: &str =
    "a.py:9:1: KNR002 [*] Convert `isinstance` chain on `value` to `match`\n";

const HINT_ONE: &str = "[*] 1 fixable with the `--fix` option.\n";
const HINT_TWO: &str = "[*] 2 fixable with the `--fix` option.\n";

/// A chain on `other` (three arms, no `else`) that starts at row 8 of `TWO_CHAINS`.
const OTHER_CHAIN: &str = "\
if other == 1:
    pass
elif other == 2:
    pass
elif other == 3:
    pass
";

const OTHER_CHAIN_FIXED: &str = "\
match other:
    case 1:
        pass
    case 2:
        pass
    case 3:
        pass
";

/// Three `isinstance` arms on builtin types, a KNR002 chain with a safe fix.
const ISINSTANCE_CHAIN: &str = "\
if isinstance(value, int):
    pass
elif isinstance(value, str):
    pass
elif isinstance(value, float):
    pass
";

/// The KNR001 chain on `status` (three arms, no `else`); `comment` follows the `if` line's colon.
fn status_chain(comment: &str) -> String {
    format!(
        "if status == 200:{comment}\n    pass\nelif status == 404:\n    pass\n\
         elif status == 500:\n    pass\n"
    )
}

/// The `status` chain, a blank line, then `OTHER_CHAIN` at row 8; `comment` goes after the
/// colon of the first `if`.
fn two_chains(comment: &str) -> String {
    format!("{}\n{OTHER_CHAIN}", status_chain(comment))
}

/// The `status` chain, a blank line, then `ISINSTANCE_CHAIN` at row 9, under `header`.
fn mixed_chains(header: &str) -> String {
    format!("{header}\n{}\n{ISINSTANCE_CHAIN}", status_chain(""))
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

/// The `-` and `+` lines of a unified diff, without the two header lines.
fn changed_lines(diff: &str) -> (Vec<&str>, Vec<&str>) {
    let removed = diff
        .lines()
        .skip(2)
        .filter_map(|line| line.strip_prefix('-'))
        .collect();
    let added = diff
        .lines()
        .skip(2)
        .filter_map(|line| line.strip_prefix('+'))
        .collect();
    (removed, added)
}

// `# noqa` on the `if` line: text and json

#[test]
fn a_noqa_on_the_if_line_of_the_only_chain_gives_all_checks_passed() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &status_chain("  # noqa: KNR001"));

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        "All checks passed!\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn a_noqa_on_the_if_line_of_the_only_chain_gives_an_empty_json_array() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &status_chain("  # noqa: KNR001"));

    let output = check_in(tmp.path(), &["a.py", "--output-format", "json"]);

    assert_eq!(
        json_array(&output),
        Vec::<Value>::new(),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn a_plain_comment_on_the_if_line_is_still_reported() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &status_chain("  # a comment"));

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        format!("{STATUS_FINDING}Found 1 error.\n{HINT_ONE}"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn a_noqa_on_one_of_two_chains_lists_and_counts_only_the_other() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &two_chains("  # noqa: KNR001"));

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        format!("{OTHER_FINDING}Found 1 error.\n{HINT_ONE}"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn a_noqa_on_one_of_two_chains_leaves_one_json_entry_for_the_other() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &two_chains("  # noqa: KNR001"));

    let output = check_in(tmp.path(), &["a.py", "--output-format", "json"]);

    let items = json_array(&output);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["code"], "KNR001");
    assert_eq!(items[0]["filename"], "a.py");
    assert_eq!(items[0]["location"]["row"], 8);
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn two_chains_with_a_plain_comment_are_both_reported() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &two_chains("  # a comment"));

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        format!("{STATUS_FINDING}{OTHER_FINDING}Found 2 errors.\n{HINT_TWO}"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn a_noqa_in_one_of_two_files_leaves_only_the_other_files_finding_counted() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &status_chain("  # noqa: KNR001"));
    write(tmp.path(), "b.py", &status_chain("  # a comment"));

    let output = check_in(tmp.path(), &["."]);

    assert_eq!(
        stdout(&output),
        format!(
            "{}Found 1 error.\n{HINT_ONE}",
            STATUS_FINDING.replace("a.py", "b.py")
        ),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn a_plain_comment_in_both_files_reports_both() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &status_chain("  # a comment"));
    write(tmp.path(), "b.py", &status_chain("  # a comment"));

    let output = check_in(tmp.path(), &["."]);

    assert_eq!(
        stdout(&output),
        format!(
            "{STATUS_FINDING}{}Found 2 errors.\n{HINT_TWO}",
            STATUS_FINDING.replace("a.py", "b.py")
        ),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

// `--fix`

#[test]
fn fix_leaves_the_suppressed_chain_as_written_and_fixes_the_other() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    let suppressed = status_chain("  # noqa: KNR001");
    write(tmp.path(), "a.py", &two_chains("  # noqa: KNR001"));

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(
        read(tmp.path(), "a.py"),
        format!("{suppressed}\n{OTHER_CHAIN_FIXED}")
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
fn fix_of_a_file_with_only_a_suppressed_chain_changes_nothing() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    let source = status_chain("  # noqa: KNR001");
    write(tmp.path(), "a.py", &source);

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(read(tmp.path(), "a.py"), source);
    assert_eq!(
        stdout(&output),
        "All checks passed!\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn fix_of_two_chains_with_a_plain_comment_fixes_both() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    let source = two_chains("  # a comment");
    write(tmp.path(), "a.py", &source);

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(
        stdout(&output),
        "Found 2 errors (2 fixed, 0 remaining).\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
    let fixed = read(tmp.path(), "a.py");
    assert!(fixed.starts_with("match status:\n"), "{fixed}");
    assert!(fixed.ends_with(OTHER_CHAIN_FIXED), "{fixed}");
}

// `--diff`

#[test]
fn diff_of_a_file_with_only_a_suppressed_chain_prints_nothing_and_exits_0() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    let source = status_chain("  # noqa: KNR001");
    write(tmp.path(), "a.py", &source);

    let output = check_in(tmp.path(), &["a.py", "--diff"]);

    assert_eq!(stdout(&output), "");
    assert_eq!(stderr(&output), "");
    assert_eq!(exit_code(&output), Some(0));
    assert_eq!(read(tmp.path(), "a.py"), source);
}

#[test]
fn diff_of_a_file_with_both_chains_has_a_hunk_for_the_unsuppressed_one_only() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    let source = two_chains("  # noqa: KNR001");
    write(tmp.path(), "a.py", &source);

    let output = check_in(tmp.path(), &["a.py", "--diff"]);

    let out = stdout(&output);
    assert!(out.starts_with("--- a.py\n+++ a.py\n@@"), "stdout: {out:?}");
    let (removed, added) = changed_lines(&out);
    assert_eq!(removed, OTHER_CHAIN.lines().collect::<Vec<_>>(), "{out}");
    assert_eq!(
        added,
        OTHER_CHAIN_FIXED.lines().collect::<Vec<_>>(),
        "{out}"
    );
    assert_eq!(stderr(&output), "Would fix 1 error.\n");
    assert_eq!(exit_code(&output), Some(1));
    assert_eq!(read(tmp.path(), "a.py"), source);
}

#[test]
fn diff_of_two_chains_with_a_plain_comment_has_a_hunk_for_each() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &two_chains("  # a comment"));

    let output = check_in(tmp.path(), &["a.py", "--diff"]);

    let out = stdout(&output);
    assert!(out.starts_with("--- a.py\n+++ a.py\n@@"), "stdout: {out:?}");
    assert!(out.contains("-if status == 200:"), "stdout: {out:?}");
    assert!(out.contains("-if other == 1:\n"), "stdout: {out:?}");
    assert_eq!(stderr(&output), "Would fix 2 errors.\n");
    assert_eq!(exit_code(&output), Some(1));
}

// `# knar: ignore[...]`

#[test]
fn a_knar_ignore_on_the_if_line_gives_all_checks_passed() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "a.py",
        &status_chain("  # knar: ignore[KNR001]"),
    );

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        "All checks passed!\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn a_knar_ignore_on_one_of_two_chains_lists_only_the_other() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &two_chains("  # knar: ignore[KNR001]"));

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        format!("{OTHER_FINDING}Found 1 error.\n{HINT_ONE}"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

// File-level `# knar: noqa`

#[test]
fn a_file_level_knar_noqa_on_the_first_line_gives_all_checks_passed() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "a.py",
        &format!("# knar: noqa\n{}", two_chains("")),
    );

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        "All checks passed!\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn a_file_level_knar_noqa_on_the_last_line_gives_all_checks_passed() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "a.py",
        &format!("{}# knar: noqa\n", two_chains("")),
    );

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        "All checks passed!\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn a_file_level_knar_noqa_gives_an_empty_json_array() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "a.py",
        &format!("# knar: noqa\n{}", two_chains("")),
    );

    let output = check_in(tmp.path(), &["a.py", "--output-format", "json"]);

    assert_eq!(
        json_array(&output),
        Vec::<Value>::new(),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn fix_leaves_a_file_with_a_file_level_knar_noqa_unchanged() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    let source = format!("# knar: noqa\n{}", two_chains(""));
    write(tmp.path(), "a.py", &source);

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    assert_eq!(read(tmp.path(), "a.py"), source);
    assert_eq!(
        stdout(&output),
        "All checks passed!\n",
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn a_file_with_a_plain_comment_header_is_still_reported() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "a.py",
        &format!("# a comment\n{}", status_chain("")),
    );

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        format!(
            "{}Found 1 error.\n{HINT_ONE}",
            STATUS_FINDING.replace("a.py:1:1", "a.py:2:1")
        ),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn a_file_level_knar_noqa_with_a_code_keeps_the_findings_of_other_rules() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &mixed_chains("# knar: noqa: KNR001"));

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        format!("{ISINSTANCE_FINDING}Found 1 error.\n{HINT_ONE}"),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn a_mixed_file_with_a_plain_comment_header_reports_both_rules() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &mixed_chains("# a comment"));

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(
        stdout(&output),
        format!(
            "{}{ISINSTANCE_FINDING}Found 2 errors.\n{HINT_TWO}",
            STATUS_FINDING.replace("a.py:1:1", "a.py:2:1")
        ),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(exit_code(&output), Some(1));
}

// Syntax errors are never suppressed

#[test]
fn a_syntax_error_is_still_printed_in_a_file_with_a_file_level_knar_noqa() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", "# knar: noqa\nx = = 1\n");

    let output = check_in(tmp.path(), &["a.py"]);

    let out = stdout(&output);
    assert!(out.starts_with("a.py:2:"), "stdout: {out}");
    assert!(out.contains(": SyntaxError: "), "stdout: {out}");
    assert!(out.ends_with("Found 1 error.\n"), "stdout: {out}");
    assert_eq!(exit_code(&output), Some(1));
}

#[test]
fn a_syntax_error_is_still_printed_when_its_line_has_a_noqa() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", "x = 1\ny = = 2  # noqa\n");

    let output = check_in(tmp.path(), &["a.py"]);

    let out = stdout(&output);
    assert!(out.starts_with("a.py:2:"), "stdout: {out}");
    assert!(out.contains(": SyntaxError: "), "stdout: {out}");
    assert!(out.ends_with("Found 1 error.\n"), "stdout: {out}");
    assert_eq!(exit_code(&output), Some(1));
}
