//! `knar check` and its configuration: `knar.toml` and `[tool.knar]` discovery, the target
//! version, rule selection (config and `--select`, `--ignore`, `--extend-select`),
//! `exclude` and `--force-exclude`, `per-file-ignores`, `rules.<rule-name>.min-branches`,
//! and the config errors.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

/// Three arms (`if`, `elif`, `elif`) comparing `status`, one call each: KNR001, fixable
/// on every target version.
const KNR001_CHAIN: &str = "\
if status == 200:
    handle_ok()
elif status == 404:
    handle_missing()
elif status == 500:
    retry()
";

/// Three `isinstance` arms on builtin types: KNR002, a safe fix, needs Python 3.10.
const KNR002_CHAIN: &str = "\
if isinstance(value, int):
    pass
elif isinstance(value, str):
    pass
elif isinstance(value, float):
    pass
";

/// Two arms: below the default `min-branches` of 3.
const KNR001_TWO_ARMS: &str = "\
if status == 200:
    handle_ok()
elif status == 404:
    handle_missing()
";

const KNR002_TWO_ARMS: &str = "\
if isinstance(value, int):
    pass
elif isinstance(value, str):
    pass
";

/// One KNR001 chain, then one KNR002 chain.
fn both() -> String {
    format!("{KNR001_CHAIN}\n\n{KNR002_CHAIN}")
}

const ALL_PASSED: &str = "All checks passed!\n";

/// Runs `knar check <args>` with `dir` as the working directory.
fn check_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_knar"))
        .arg("check")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("the knar binary runs")
}

/// Runs `knar check <args> --output-format json` with `dir` as the working directory.
fn check_json(dir: &Path, args: &[&str]) -> Output {
    let mut all = args.to_vec();
    all.extend(["--output-format", "json"]);
    check_in(dir, &all)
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
    let value: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "stdout is valid JSON ({error}); stdout: {}; stderr: {}",
            stdout(output),
            stderr(output)
        )
    });
    match value {
        Value::Array(items) => items,
        other => panic!("expected a JSON array, got {other}"),
    }
}

/// The findings of a json run as sorted `<file>:<code>` strings.
fn findings(output: &Output) -> Vec<String> {
    let mut found: Vec<String> = json_array(output)
        .iter()
        .map(|finding| {
            format!(
                "{}:{}",
                finding["filename"].as_str().expect("a filename"),
                finding["code"].as_str().expect("a code")
            )
        })
        .collect();
    found.sort();
    found
}

/// Asserts a json run found exactly `expected` (sorted) and exited `code`.
fn assert_findings(output: &Output, expected: &[&str], code: i32) {
    assert_eq!(findings(output), expected, "stderr: {}", stderr(output));
    assert_eq!(exit_code(output), Some(code), "stderr: {}", stderr(output));
}

/// Asserts a config error: exit 2, and one stderr line that starts with `error: ` and
/// reads `<path ending in file>: <detail>`.
fn assert_config_error(output: &Output, file: &str, detail: &str) {
    let err = stderr(output);
    let wanted = format!("{file}: {detail}");
    let line = err
        .lines()
        .find(|line| line.contains(&wanted))
        .unwrap_or_else(|| panic!("no stderr line contains {wanted:?}; stderr: {err:?}"));
    assert!(line.starts_with("error: "), "stderr line: {line:?}");
    assert_eq!(exit_code(output), Some(2), "stderr: {err}");
}

fn pyproject(requires_python: &str) -> String {
    format!("[project]\nname = \"demo\"\nrequires-python = \"{requires_python}\"\n")
}

// Sanity: the sources report what the tests below rely on

#[test]
fn without_a_config_both_chains_are_reported() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &both());

    let output = check_json(tmp.path(), &["a.py"]);

    assert_findings(&output, &["a.py:KNR001", "a.py:KNR002"], 1);
}

// 1. Discovery

#[test]
fn knar_toml_alone_configures_the_directory() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "select = [\"KNR002\"]\n");
    write(tmp.path(), "a.py", &both());

    let output = check_json(tmp.path(), &["a.py"]);

    assert_findings(&output, &["a.py:KNR002"], 1);
}

#[test]
fn tool_knar_in_pyproject_alone_configures_the_directory() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "pyproject.toml",
        "[project]\nname = \"demo\"\n\n[tool.knar]\nselect = [\"KNR001\"]\n",
    );
    write(tmp.path(), "a.py", &both());

    let output = check_json(tmp.path(), &["a.py"]);

    assert_findings(&output, &["a.py:KNR001"], 1);
}

#[test]
fn the_config_of_a_parent_directory_applies_to_a_file_below_it() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "select = [\"KNR002\"]\n");
    write(tmp.path(), "src/pkg/a.py", &both());

    let output = check_json(tmp.path(), &["."]);

    assert_findings(&output, &["src/pkg/a.py:KNR002"], 1);
}

#[test]
fn knar_toml_wins_over_tool_knar_in_the_same_directory() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "select = [\"KNR001\"]\n");
    write(
        tmp.path(),
        "pyproject.toml",
        "[project]\nname = \"demo\"\n\n[tool.knar]\nselect = [\"KNR002\"]\n",
    );
    write(tmp.path(), "a.py", &both());

    let output = check_json(tmp.path(), &["a.py"]);

    assert_findings(&output, &["a.py:KNR001"], 1);
}

#[test]
fn requires_python_of_the_pyproject_beside_knar_toml_still_applies() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "select = [\"KNR002\"]\n");
    write(tmp.path(), "pyproject.toml", &pyproject(">=3.9"));
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py"]);

    // KNR001 is deselected and KNR002 needs Python 3.10.
    assert_eq!(stdout(&output), ALL_PASSED, "stderr: {}", stderr(&output));
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn a_nested_knar_toml_beats_tool_knar_of_the_parent_and_nothing_is_merged() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "pyproject.toml",
        "[project]\nname = \"demo\"\n\n[tool.knar]\nignore = [\"KNR002\"]\n",
    );
    write(tmp.path(), "sub/knar.toml", "select = [\"KNR002\"]\n");
    write(tmp.path(), "top.py", &both());
    write(tmp.path(), "sub/a.py", &both());

    let output = check_json(tmp.path(), &["."]);

    // The parent ignores KNR002; the nested file selects it and inherits nothing.
    assert_findings(&output, &["sub/a.py:KNR002", "top.py:KNR001"], 1);
}

#[test]
fn an_invalid_knar_toml_exits_2_naming_the_file() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "select = [\n");
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py"]);

    assert_config_error(&output, "knar.toml", "Invalid TOML");
    assert_eq!(stdout(&output), "");
}

// 2. Target version

#[test]
fn target_version_in_the_config_silences_knr002() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "target-version = \"py39\"\n");
    write(tmp.path(), "a.py", KNR002_CHAIN);

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(stdout(&output), ALL_PASSED, "stderr: {}", stderr(&output));
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn the_target_version_flag_overrides_the_config() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    // `select` makes the run differ from one that ignores the config.
    write(
        tmp.path(),
        "knar.toml",
        "target-version = \"py39\"\nselect = [\"KNR002\"]\n",
    );
    write(tmp.path(), "a.py", &both());

    let without_flag = check_in(tmp.path(), &["a.py"]);
    let with_flag = check_json(tmp.path(), &["a.py", "--target-version", "py310"]);

    assert_eq!(stdout(&without_flag), ALL_PASSED);
    assert_eq!(exit_code(&without_flag), Some(0));
    assert_findings(&with_flag, &["a.py:KNR002"], 1);
}

#[test]
fn the_config_target_version_beats_requires_python() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "pyproject.toml",
        &format!(
            "{}\n[tool.knar]\ntarget-version = \"py312\"\n",
            pyproject(">=3.9")
        ),
    );
    write(tmp.path(), "a.py", KNR002_CHAIN);

    let output = check_json(tmp.path(), &["a.py"]);

    assert_findings(&output, &["a.py:KNR002"], 1);
}

#[test]
fn the_config_target_version_below_requires_python_silences_knr002() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "pyproject.toml",
        &format!(
            "{}\n[tool.knar]\ntarget-version = \"py38\"\n",
            pyproject(">=3.12")
        ),
    );
    write(tmp.path(), "a.py", KNR002_CHAIN);

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(stdout(&output), ALL_PASSED, "stderr: {}", stderr(&output));
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn an_invalid_config_target_version_exits_2() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "pyproject.toml",
        "[project]\nname = \"demo\"\n\n[tool.knar]\ntarget-version = \"py36\"\n",
    );
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py"]);

    assert_config_error(
        &output,
        "pyproject.toml",
        "`tool.knar.target-version`: invalid target version `py36`, expected py37 to py314",
    );
}

// 3. select and ignore in the config

#[test]
fn select_with_a_full_code_reports_only_that_rule() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "select = [\"KNR001\"]\n");
    write(tmp.path(), "a.py", &both());

    let output = check_json(tmp.path(), &["a.py"]);

    assert_findings(&output, &["a.py:KNR001"], 1);
}

#[test]
fn ignore_with_a_full_code_drops_that_rule() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "ignore = [\"KNR001\"]\n");
    write(tmp.path(), "a.py", &both());

    let output = check_json(tmp.path(), &["a.py"]);

    assert_findings(&output, &["a.py:KNR002"], 1);
}

#[test]
fn ignore_matches_by_prefix() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "ignore = [\"KNR00\"]\n");
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(stdout(&output), ALL_PASSED, "stderr: {}", stderr(&output));
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn select_matches_by_prefix() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "knar.toml",
        "select = [\"KNR00\"]\nignore = [\"KNR002\"]\n",
    );
    write(tmp.path(), "a.py", &both());

    let output = check_json(tmp.path(), &["a.py"]);

    assert_findings(&output, &["a.py:KNR001"], 1);
}

#[test]
fn select_all_with_an_ignore_drops_the_ignored_rule() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "knar.toml",
        "select = [\"ALL\"]\nignore = [\"KNR002\"]\n",
    );
    write(tmp.path(), "a.py", &both());

    let output = check_json(tmp.path(), &["a.py"]);

    assert_findings(&output, &["a.py:KNR001"], 1);
}

#[test]
fn an_empty_select_selects_nothing() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "select = []\n");
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(stdout(&output), ALL_PASSED, "stderr: {}", stderr(&output));
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn a_more_specific_select_beats_a_shorter_ignore() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "knar.toml",
        "select = [\"KNR001\"]\nignore = [\"KNR\"]\n",
    );
    write(tmp.path(), "a.py", &both());

    let output = check_json(tmp.path(), &["a.py"]);

    assert_findings(&output, &["a.py:KNR001"], 1);
}

#[test]
fn an_unknown_selector_in_select_exits_2_naming_the_file() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "select = [\"KNR9\"]\n");
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py"]);

    assert_config_error(
        &output,
        "knar.toml",
        "`select`: unknown rule selector `KNR9`",
    );
}

#[test]
fn an_unknown_selector_in_ignore_exits_2_naming_the_file() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "pyproject.toml",
        "[project]\nname = \"demo\"\n\n[tool.knar]\nignore = [\"KNR9\"]\n",
    );
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py"]);

    assert_config_error(
        &output,
        "pyproject.toml",
        "`tool.knar.ignore`: unknown rule selector `KNR9`",
    );
}

#[test]
fn fix_leaves_the_chain_of_a_deselected_rule_untouched() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "select = [\"KNR002\"]\n");
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    let fixed = read(tmp.path(), "a.py");
    assert!(
        fixed.starts_with(KNR001_CHAIN),
        "the KNR001 chain changed: {fixed}"
    );
    assert!(fixed.contains("match value:"), "KNR002 not fixed: {fixed}");
    assert!(!fixed.contains("isinstance"), "KNR002 not fixed: {fixed}");
    assert_eq!(exit_code(&output), Some(0), "stderr: {}", stderr(&output));
}

#[test]
fn diff_has_no_hunk_for_a_deselected_rule() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "select = [\"KNR002\"]\n");
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py", "--diff"]);

    let out = stdout(&output);
    assert!(out.contains("match value:"), "stdout: {out}");
    assert!(!out.contains("match status"), "stdout: {out}");
    assert_eq!(read(tmp.path(), "a.py"), both());
}

#[test]
fn diff_of_a_file_whose_only_chain_is_deselected_prints_nothing() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "select = [\"KNR002\"]\n");
    write(tmp.path(), "a.py", KNR001_CHAIN);

    let output = check_in(tmp.path(), &["a.py", "--diff"]);

    assert_eq!(stdout(&output), "", "stderr: {}", stderr(&output));
    assert_eq!(exit_code(&output), Some(0));
}

// 4. Selection flags

#[test]
fn select_flag_replaces_the_config_select() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "select = [\"KNR001\"]\n");
    write(tmp.path(), "a.py", &both());

    let output = check_json(tmp.path(), &["a.py", "--select", "KNR002"]);

    assert_findings(&output, &["a.py:KNR002"], 1);
}

#[test]
fn select_flag_without_a_config_limits_the_rules() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &both());

    let output = check_json(tmp.path(), &["a.py", "--select", "KNR001"]);

    assert_findings(&output, &["a.py:KNR001"], 1);
}

#[test]
fn ignore_flag_drops_a_rule() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &both());

    let output = check_json(tmp.path(), &["a.py", "--ignore", "KNR001"]);

    assert_findings(&output, &["a.py:KNR002"], 1);
}

#[test]
fn ignore_flag_adds_to_the_config_ignore() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "ignore = [\"KNR001\"]\n");
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py", "--ignore", "KNR002"]);

    assert_eq!(stdout(&output), ALL_PASSED, "stderr: {}", stderr(&output));
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn extend_select_flag_re_adds_a_rule_over_the_config_select() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "select = [\"KNR002\"]\n");
    write(tmp.path(), "a.py", &both());

    let output = check_json(tmp.path(), &["a.py", "--extend-select", "KNR001"]);

    assert_findings(&output, &["a.py:KNR001", "a.py:KNR002"], 1);
}

#[test]
fn select_flag_takes_a_comma_separated_list() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "select = [\"KNR001\"]\n");
    write(tmp.path(), "a.py", &both());

    let output = check_json(tmp.path(), &["a.py", "--select", "KNR001,KNR002"]);

    assert_findings(&output, &["a.py:KNR001", "a.py:KNR002"], 1);
}

#[test]
fn ignore_flag_takes_a_comma_separated_list() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py", "--ignore", "KNR001,KNR002"]);

    assert_eq!(stdout(&output), ALL_PASSED, "stderr: {}", stderr(&output));
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn select_flag_can_be_repeated() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "select = []\n");
    write(tmp.path(), "a.py", &both());

    let output = check_json(
        tmp.path(),
        &["a.py", "--select", "KNR001", "--select", "KNR002"],
    );

    assert_findings(&output, &["a.py:KNR001", "a.py:KNR002"], 1);
}

#[test]
fn select_flag_matches_by_prefix() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "select = []\n");
    write(tmp.path(), "a.py", &both());

    let output = check_json(tmp.path(), &["a.py", "--select", "KNR00"]);

    assert_findings(&output, &["a.py:KNR001", "a.py:KNR002"], 1);
}

#[test]
fn an_unknown_select_flag_value_exits_2() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py", "--select", "KNR9"]);

    assert_eq!(exit_code(&output), Some(2));
    assert_eq!(stdout(&output), "");
    assert!(
        stderr(&output).contains("KNR9"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn an_unknown_ignore_flag_value_exits_2() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py", "--ignore", "KNR001,KNR9"]);

    assert_eq!(exit_code(&output), Some(2));
    assert_eq!(stdout(&output), "");
    assert!(
        stderr(&output).contains("KNR9"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn an_unknown_extend_select_flag_value_exits_2() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py", "--extend-select", "KNR9"]);

    assert_eq!(exit_code(&output), Some(2));
    assert_eq!(stdout(&output), "");
    assert!(
        stderr(&output).contains("KNR9"),
        "stderr: {}",
        stderr(&output)
    );
}

// 5. exclude

#[test]
fn a_file_under_build_is_skipped_by_default() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "build/a.py", KNR001_CHAIN);
    write(tmp.path(), "src/b.py", KNR001_CHAIN);

    let output = check_json(tmp.path(), &["."]);

    assert_findings(&output, &["src/b.py:KNR001"], 1);
}

#[test]
fn every_default_exclude_directory_is_skipped() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    for dir in [
        "__pypackages__",
        "_build",
        "buck-out",
        "build",
        "dist",
        "node_modules",
        "site-packages",
        "venv",
    ] {
        write(tmp.path(), &format!("{dir}/a.py"), KNR001_CHAIN);
    }
    write(tmp.path(), "src/b.py", KNR001_CHAIN);

    let output = check_json(tmp.path(), &["."]);

    assert_findings(&output, &["src/b.py:KNR001"], 1);
}

#[test]
fn a_nested_build_directory_is_skipped_too() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "pkg/build/a.py", KNR001_CHAIN);
    write(tmp.path(), "pkg/b.py", KNR001_CHAIN);

    let output = check_json(tmp.path(), &["."]);

    assert_findings(&output, &["pkg/b.py:KNR001"], 1);
}

#[test]
fn an_empty_exclude_checks_the_build_directory() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "exclude = []\n");
    write(tmp.path(), "build/a.py", KNR001_CHAIN);
    write(tmp.path(), "src/b.py", KNR001_CHAIN);

    let output = check_json(tmp.path(), &["."]);

    assert_findings(&output, &["build/a.py:KNR001", "src/b.py:KNR001"], 1);
}

#[test]
fn exclude_replaces_the_default_list() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "exclude = [\"legacy\"]\n");
    write(tmp.path(), "build/a.py", KNR001_CHAIN);
    write(tmp.path(), "legacy/c.py", KNR001_CHAIN);
    write(tmp.path(), "src/b.py", KNR001_CHAIN);

    let output = check_json(tmp.path(), &["."]);

    assert_findings(&output, &["build/a.py:KNR001", "src/b.py:KNR001"], 1);
}

#[test]
fn extend_exclude_adds_to_the_default_list() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "knar.toml",
        "extend-exclude = [\"generated\"]\n",
    );
    write(tmp.path(), "build/a.py", KNR001_CHAIN);
    write(tmp.path(), "generated/c.py", KNR001_CHAIN);
    write(tmp.path(), "src/b.py", KNR001_CHAIN);

    let output = check_json(tmp.path(), &["."]);

    assert_findings(&output, &["src/b.py:KNR001"], 1);
}

#[test]
fn exclude_accepts_a_file_glob() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "extend-exclude = [\"*_pb2.py\"]\n");
    write(tmp.path(), "src/api_pb2.py", KNR001_CHAIN);
    write(tmp.path(), "src/b.py", KNR001_CHAIN);

    let output = check_json(tmp.path(), &["."]);

    assert_findings(&output, &["src/b.py:KNR001"], 1);
}

#[test]
fn exclude_in_tool_knar_applies_relative_to_the_pyproject_directory() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "proj/pyproject.toml",
        "[project]\nname = \"demo\"\n\n[tool.knar]\nextend-exclude = [\"/skipped\"]\n",
    );
    write(tmp.path(), "proj/skipped/a.py", KNR001_CHAIN);
    write(tmp.path(), "proj/src/skipped/b.py", KNR001_CHAIN);

    let output = check_json(tmp.path(), &["proj"]);

    assert_findings(&output, &["proj/src/skipped/b.py:KNR001"], 1);
}

/// Regression guard: passes before the config exists.
#[test]
fn a_named_file_under_build_is_checked_without_force_exclude() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "build/a.py", KNR001_CHAIN);

    let output = check_json(tmp.path(), &["build/a.py"]);

    assert_findings(&output, &["build/a.py:KNR001"], 1);
}

#[test]
fn a_named_excluded_file_is_checked_without_force_exclude() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "knar.toml",
        "extend-exclude = [\"generated\"]\n",
    );
    write(tmp.path(), "generated/a.py", KNR001_CHAIN);

    let output = check_json(tmp.path(), &["generated/a.py"]);

    assert_findings(&output, &["generated/a.py:KNR001"], 1);
}

// 5a. --force-exclude

#[test]
fn force_exclude_skips_a_named_file_under_build() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "build/a.py", KNR001_CHAIN);

    let output = check_in(tmp.path(), &["--force-exclude", "build/a.py"]);

    assert_eq!(stdout(&output), ALL_PASSED);
    assert_eq!(stderr(&output), "");
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn force_exclude_with_json_prints_an_empty_array() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "build/a.py", KNR001_CHAIN);

    let output = check_json(tmp.path(), &["--force-exclude", "build/a.py"]);

    assert_eq!(stdout(&output).trim(), "[]");
    assert_eq!(stderr(&output), "");
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn force_exclude_skips_a_named_file_matched_by_gitignore() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), ".gitignore", "ignored.py\n");
    write(tmp.path(), "ignored.py", KNR001_CHAIN);

    let output = check_in(tmp.path(), &["--force-exclude", "ignored.py"]);

    assert_eq!(stdout(&output), ALL_PASSED);
    assert_eq!(stderr(&output), "");
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn force_exclude_skips_a_named_file_in_a_hidden_directory() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), ".hidden/a.py", KNR001_CHAIN);

    let output = check_in(tmp.path(), &["--force-exclude", ".hidden/a.py"]);

    assert_eq!(stdout(&output), ALL_PASSED);
    assert_eq!(stderr(&output), "");
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn force_exclude_skips_a_named_file_matched_by_extend_exclude() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "knar.toml",
        "extend-exclude = [\"generated\"]\n",
    );
    write(tmp.path(), "generated/a.py", KNR001_CHAIN);

    let output = check_in(tmp.path(), &["--force-exclude", "generated/a.py"]);

    assert_eq!(stdout(&output), ALL_PASSED);
    assert_eq!(stderr(&output), "");
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn force_exclude_skips_a_named_file_matched_by_exclude() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "exclude = [\"legacy\"]\n");
    write(tmp.path(), "legacy/a.py", KNR001_CHAIN);

    let output = check_in(tmp.path(), &["--force-exclude", "legacy/a.py"]);

    assert_eq!(stdout(&output), ALL_PASSED);
    assert_eq!(stderr(&output), "");
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn force_exclude_checks_the_named_files_that_are_not_excluded() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "build/a.py", KNR001_CHAIN);
    write(tmp.path(), "src/b.py", KNR001_CHAIN);

    let output = check_json(tmp.path(), &["--force-exclude", "build/a.py", "src/b.py"]);

    assert_findings(&output, &["src/b.py:KNR001"], 1);
}

#[test]
fn force_exclude_still_checks_a_named_directory() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "build/a.py", KNR001_CHAIN);

    let output = check_json(tmp.path(), &["--force-exclude", "build"]);

    assert_findings(&output, &["build/a.py:KNR001"], 1);
}

#[test]
fn force_exclude_with_fix_leaves_an_excluded_file_untouched() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "build/a.py", KNR001_CHAIN);

    let output = check_in(tmp.path(), &["--force-exclude", "--fix", "build/a.py"]);

    assert_eq!(read(tmp.path(), "build/a.py"), KNR001_CHAIN);
    assert_eq!(stdout(&output), ALL_PASSED);
    assert_eq!(exit_code(&output), Some(0));
}

// 6. per-file-ignores

#[test]
fn per_file_ignores_drop_a_rule_under_the_matching_glob_only() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "knar.toml",
        "[per-file-ignores]\n\"tests/**\" = [\"KNR001\"]\n",
    );
    write(tmp.path(), "src/a.py", &both());
    write(tmp.path(), "tests/test_a.py", &both());

    let output = check_json(tmp.path(), &["."]);

    assert_findings(
        &output,
        &[
            "src/a.py:KNR001",
            "src/a.py:KNR002",
            "tests/test_a.py:KNR002",
        ],
        1,
    );
}

#[test]
fn per_file_ignores_in_tool_knar_apply_too() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "pyproject.toml",
        "[project]\nname = \"demo\"\n\n[tool.knar.per-file-ignores]\n\"tests/**\" = [\"KNR\"]\n",
    );
    write(tmp.path(), "src/a.py", &both());
    write(tmp.path(), "tests/test_a.py", &both());

    let output = check_json(tmp.path(), &["."]);

    assert_findings(&output, &["src/a.py:KNR001", "src/a.py:KNR002"], 1);
}

#[test]
fn fix_leaves_a_per_file_ignored_chain_untouched() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "knar.toml",
        "[per-file-ignores]\n\"tests/**\" = [\"KNR001\"]\n",
    );
    write(tmp.path(), "tests/test_a.py", &both());

    let output = check_in(tmp.path(), &["--fix", "tests/test_a.py"]);

    let fixed = read(tmp.path(), "tests/test_a.py");
    assert!(
        fixed.starts_with(KNR001_CHAIN),
        "the KNR001 chain changed: {fixed}"
    );
    assert!(!fixed.contains("isinstance"), "KNR002 not fixed: {fixed}");
    assert_eq!(exit_code(&output), Some(0), "stderr: {}", stderr(&output));
}

#[test]
fn an_unknown_selector_in_per_file_ignores_exits_2() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "knar.toml",
        "[per-file-ignores]\n\"tests/**\" = [\"KNR9\"]\n",
    );
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py"]);

    assert_config_error(
        &output,
        "knar.toml",
        "`per-file-ignores.tests/**`: unknown rule selector `KNR9`",
    );
}

// 7. rules.<rule-name>.min-branches

#[test]
fn two_arm_chains_are_not_reported_by_default() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "a.py",
        &format!("{KNR001_TWO_ARMS}\n\n{KNR002_TWO_ARMS}"),
    );

    let output = check_in(tmp.path(), &["a.py"]);

    assert_eq!(stdout(&output), ALL_PASSED);
    assert_eq!(exit_code(&output), Some(0));
}

#[test]
fn min_branches_2_reports_a_two_arm_knr001_chain_and_not_a_two_arm_knr002_chain() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "knar.toml",
        "[rules.if-chain-to-match]\nmin-branches = 2\n",
    );
    write(
        tmp.path(),
        "a.py",
        &format!("{KNR001_TWO_ARMS}\n\n{KNR002_TWO_ARMS}"),
    );

    let output = check_json(tmp.path(), &["a.py"]);

    assert_findings(&output, &["a.py:KNR001"], 1);
}

#[test]
fn min_branches_2_in_tool_knar_reports_a_two_arm_knr002_chain_and_not_a_two_arm_knr001_chain() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "pyproject.toml",
        "[project]\nname = \"demo\"\n\n[tool.knar.rules.isinstance-chain-to-match]\nmin-branches = 2\n",
    );
    write(
        tmp.path(),
        "a.py",
        &format!("{KNR001_TWO_ARMS}\n\n{KNR002_TWO_ARMS}"),
    );

    let output = check_json(tmp.path(), &["a.py"]);

    assert_findings(&output, &["a.py:KNR002"], 1);
}

#[test]
fn a_higher_min_branches_stops_reporting_a_three_arm_chain() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "knar.toml",
        "[rules.if-chain-to-match]\nmin-branches = 4\n",
    );
    write(tmp.path(), "a.py", &both());

    let output = check_json(tmp.path(), &["a.py"]);

    assert_findings(&output, &["a.py:KNR002"], 1);
}

#[test]
fn fix_rewrites_a_two_arm_chain_with_min_branches_2() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "knar.toml",
        "[rules.if-chain-to-match]\nmin-branches = 2\n",
    );
    write(
        tmp.path(),
        "a.py",
        &format!("{KNR001_TWO_ARMS}\n\n{KNR002_TWO_ARMS}"),
    );

    let output = check_in(tmp.path(), &["a.py", "--fix"]);

    let fixed = read(tmp.path(), "a.py");
    assert!(fixed.starts_with("match status:\n"), "fixed: {fixed}");
    assert!(
        fixed.ends_with(KNR002_TWO_ARMS),
        "the two-arm KNR002 chain changed: {fixed}"
    );
    assert_eq!(exit_code(&output), Some(0), "stderr: {}", stderr(&output));
}

#[test]
fn min_branches_below_2_exits_2() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "knar.toml",
        "[rules.if-chain-to-match]\nmin-branches = 1\n",
    );
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py"]);

    assert_config_error(
        &output,
        "knar.toml",
        "`rules.if-chain-to-match.min-branches`: must be at least 2, found 1",
    );
}

// 8. Validation

#[test]
fn an_unknown_top_level_key_in_knar_toml_exits_2() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "bogus = 1\n");
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py"]);

    assert_config_error(&output, "knar.toml", "`bogus`: unknown key");
}

#[test]
fn an_unknown_key_in_tool_knar_exits_2_with_the_full_key_path() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "pyproject.toml",
        "[project]\nname = \"demo\"\n\n[tool.knar]\nbogus = 1\n",
    );
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py"]);

    assert_config_error(&output, "pyproject.toml", "`tool.knar.bogus`: unknown key");
}

#[test]
fn an_unknown_rule_name_exits_2() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "knar.toml",
        "[rules.no-such-rule]\nmin-branches = 2\n",
    );
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py"]);

    assert_config_error(&output, "knar.toml", "`rules.no-such-rule`: unknown rule");
}

#[test]
fn an_unknown_option_of_a_rule_exits_2() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "knar.toml",
        "[rules.if-chain-to-match]\nmax-branches = 5\n",
    );
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py"]);

    assert_config_error(
        &output,
        "knar.toml",
        "`rules.if-chain-to-match.max-branches`: unknown key",
    );
}

#[test]
fn a_string_where_an_array_is_expected_exits_2() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "select = \"KNR001\"\n");
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py"]);

    assert_config_error(
        &output,
        "knar.toml",
        "`select`: expected an array of strings, found string",
    );
}

#[test]
fn a_string_where_an_integer_is_expected_exits_2() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(
        tmp.path(),
        "pyproject.toml",
        "[project]\nname = \"demo\"\n\n[tool.knar.rules.if-chain-to-match]\nmin-branches = \"3\"\n",
    );
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py"]);

    assert_config_error(
        &output,
        "pyproject.toml",
        "`tool.knar.rules.if-chain-to-match.min-branches`: expected an integer, found string",
    );
}

#[test]
fn an_integer_where_a_table_is_expected_exits_2() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "per-file-ignores = 3\n");
    write(tmp.path(), "a.py", &both());

    let output = check_in(tmp.path(), &["a.py"]);

    assert_config_error(
        &output,
        "knar.toml",
        "`per-file-ignores`: expected a table, found integer",
    );
}

#[test]
fn a_broken_config_is_reported_once_for_the_files_below_it() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "bogus = 1\n");
    write(tmp.path(), "one/a.py", &both());
    write(tmp.path(), "two/b.py", &both());

    let output = check_in(tmp.path(), &["."]);

    assert_config_error(&output, "knar.toml", "`bogus`: unknown key");
    let errors: Vec<String> = stderr(&output)
        .lines()
        .filter(|line| line.starts_with("error: "))
        .map(str::to_owned)
        .collect();
    assert_eq!(errors.len(), 1, "stderr: {}", stderr(&output));
    assert!(
        !stdout(&output).contains("KNR"),
        "the files under a broken config were linted: {}",
        stdout(&output)
    );
}

#[test]
fn a_file_under_a_good_config_is_still_linted_beside_a_broken_one() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "bad/knar.toml", "bogus = 1\n");
    write(tmp.path(), "bad/a.py", KNR001_CHAIN);
    write(tmp.path(), "good/knar.toml", "select = [\"KNR001\"]\n");
    write(tmp.path(), "good/b.py", KNR001_CHAIN);

    let output = check_in(tmp.path(), &["."]);

    assert_config_error(&output, "bad/knar.toml", "`bogus`: unknown key");
    let out = stdout(&output);
    assert!(out.contains("good/b.py:1:1: KNR001"), "stdout: {out}");
    assert!(!out.contains("bad/a.py"), "stdout: {out}");
    assert!(!out.contains("All checks passed!"), "stdout: {out}");
}

#[test]
fn an_unknown_selector_is_reported_once_for_the_files_below_it() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "knar.toml", "select = [\"KNR9\"]\n");
    write(tmp.path(), "one/a.py", &both());
    write(tmp.path(), "two/b.py", &both());

    let output = check_in(tmp.path(), &["."]);

    assert_config_error(
        &output,
        "knar.toml",
        "`select`: unknown rule selector `KNR9`",
    );
    let count = stderr(&output)
        .lines()
        .filter(|line| line.starts_with("error: "))
        .count();
    assert_eq!(count, 1, "stderr: {}", stderr(&output));
}
