//! `knar check --force-exclude` on a named file whose ancestors would be skipped by a walk:
//! a gitignored or hidden directory that holds its own `pyproject.toml` with `[tool.knar]`,
//! a default-excluded directory, and an absolute path outside the working directory.
//!
//! Every excluded case has a control: the same named file without `--force-exclude` is
//! checked and the run exits 1.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

/// Three arms (`if`, `elif`, `elif`) comparing `status`, one call each: KNR001.
const KNR001_CHAIN: &str = "\
if status == 200:
    handle_ok()
elif status == 404:
    handle_missing()
elif status == 500:
    retry()
";

const OWN_CONFIG: &str = "[tool.knar]\n";

const ALL_PASSED: &str = "All checks passed!\n";

/// A temporary directory whose name never starts with a dot (the default is `.tmpXXXX`,
/// which a walk skips as hidden).
fn temp_dir() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("knar-fe-")
        .tempdir()
        .expect("a temporary directory is created")
}

fn write(dir: &Path, relative: &str, content: &str) {
    let path = dir.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("the parent directory is created");
    }
    fs::write(path, content).expect("the file is written");
}

fn git_init(dir: &Path) {
    let status = Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .status()
        .expect("git runs");
    assert!(status.success(), "git init failed");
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

/// The file is excluded: `All checks passed!`, nothing on stderr, exit 0.
fn assert_excluded(output: &Output) {
    assert_eq!(stdout(output), ALL_PASSED, "stderr: {}", stderr(output));
    assert_eq!(stderr(output), "");
    assert_eq!(output.status.code(), Some(0));
}

/// The file is checked: its KNR001 finding is printed and the run exits 1.
fn assert_checked(output: &Output) {
    let out = stdout(output);
    assert!(
        out.contains("KNR001"),
        "stdout: {out}; stderr: {}",
        stderr(output)
    );
    assert!(out.contains("x.py:1:1"), "stdout: {out}");
    assert_eq!(output.status.code(), Some(1), "stderr: {}", stderr(output));
}

/// A repository root that ignores `vendor/` and holds `<dir>/pkg/{pyproject.toml,x.py}`.
fn repo_with_package_in(dir_name: &str) -> tempfile::TempDir {
    let tmp = temp_dir();
    git_init(tmp.path());
    write(tmp.path(), ".gitignore", "vendor/\ngen/\n");
    write(
        tmp.path(),
        &format!("{dir_name}/pkg/pyproject.toml"),
        OWN_CONFIG,
    );
    write(tmp.path(), &format!("{dir_name}/pkg/x.py"), KNR001_CHAIN);
    tmp
}

// Under the working directory

#[test]
fn force_exclude_skips_a_file_in_a_gitignored_dir_that_holds_its_own_config() {
    let tmp = repo_with_package_in("vendor");

    let output = check_in(tmp.path(), &["--force-exclude", "vendor/pkg/x.py"]);

    assert_excluded(&output);
}

#[test]
fn without_force_exclude_a_file_in_a_gitignored_dir_with_its_own_config_is_checked() {
    let tmp = repo_with_package_in("vendor");

    let output = check_in(tmp.path(), &["vendor/pkg/x.py"]);

    assert_checked(&output);
}

#[test]
fn force_exclude_skips_a_file_in_a_hidden_dir_that_holds_its_own_config() {
    let tmp = repo_with_package_in(".hidden");

    let output = check_in(tmp.path(), &["--force-exclude", ".hidden/pkg/x.py"]);

    assert_excluded(&output);
}

#[test]
fn without_force_exclude_a_file_in_a_hidden_dir_with_its_own_config_is_checked() {
    let tmp = repo_with_package_in(".hidden");

    let output = check_in(tmp.path(), &[".hidden/pkg/x.py"]);

    assert_checked(&output);
}

#[test]
fn force_exclude_skips_a_file_in_a_default_excluded_dir_that_holds_its_own_config() {
    let tmp = repo_with_package_in("build");

    let output = check_in(tmp.path(), &["--force-exclude", "build/pkg/x.py"]);

    assert_excluded(&output);
}

#[test]
fn without_force_exclude_a_file_in_a_default_excluded_dir_with_its_own_config_is_checked() {
    let tmp = repo_with_package_in("build");

    let output = check_in(tmp.path(), &["build/pkg/x.py"]);

    assert_checked(&output);
}

#[test]
fn force_exclude_json_for_a_file_in_a_gitignored_dir_prints_an_empty_array() {
    let tmp = repo_with_package_in("vendor");

    let output = check_in(
        tmp.path(),
        &[
            "--force-exclude",
            "--output-format",
            "json",
            "vendor/pkg/x.py",
        ],
    );

    assert_eq!(stdout(&output).trim(), "[]");
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn force_exclude_still_checks_a_file_outside_the_ignored_dirs() {
    let tmp = repo_with_package_in("vendor");
    write(tmp.path(), "src/x.py", KNR001_CHAIN);

    let output = check_in(tmp.path(), &["--force-exclude", "src/x.py"]);

    assert_checked(&output);
}

#[test]
fn force_exclude_checks_a_relative_file_when_the_working_directory_is_itself_hidden() {
    let tmp = temp_dir();
    let cwd = tmp.path().join(".workspace/proj");
    write(&cwd, "a.py", KNR001_CHAIN);

    let output = check_in(&cwd, &["--force-exclude", "a.py"]);

    let out = stdout(&output);
    assert!(
        out.contains("KNR001") && out.contains("a.py:1:1"),
        "stdout: {out}; stderr: {}",
        stderr(&output)
    );
    assert_eq!(output.status.code(), Some(1), "stderr: {}", stderr(&output));
}

// An absolute path outside the working directory

/// `cwd` is one temporary directory, the file lives in another one (a git repository that
/// ignores `gen/`).
struct Outside {
    cwd: tempfile::TempDir,
    repo: tempfile::TempDir,
}

fn outside() -> Outside {
    let cwd = temp_dir();
    let repo = temp_dir();
    git_init(repo.path());
    write(repo.path(), ".gitignore", "gen/\n");
    Outside { cwd, repo }
}

fn absolute(dir: &Path, relative: &str) -> String {
    dir.join(relative)
        .to_str()
        .expect("a UTF-8 path")
        .to_owned()
}

#[test]
fn force_exclude_skips_an_absolute_file_in_a_gitignored_dir_of_another_repo() {
    let o = outside();
    write(o.repo.path(), "gen/x.py", KNR001_CHAIN);
    let file = absolute(o.repo.path(), "gen/x.py");

    let output = check_in(o.cwd.path(), &["--force-exclude", &file]);

    assert_excluded(&output);
}

#[test]
fn without_force_exclude_an_absolute_file_in_a_gitignored_dir_of_another_repo_is_checked() {
    let o = outside();
    write(o.repo.path(), "gen/x.py", KNR001_CHAIN);
    let file = absolute(o.repo.path(), "gen/x.py");

    let output = check_in(o.cwd.path(), &[&file]);

    assert_checked(&output);
}

#[test]
fn force_exclude_skips_an_absolute_file_in_a_gitignored_dir_with_its_own_config() {
    let o = outside();
    write(o.repo.path(), "gen/pkg/pyproject.toml", OWN_CONFIG);
    write(o.repo.path(), "gen/pkg/x.py", KNR001_CHAIN);
    let file = absolute(o.repo.path(), "gen/pkg/x.py");

    let output = check_in(o.cwd.path(), &["--force-exclude", &file]);

    assert_excluded(&output);
}

#[test]
fn without_force_exclude_an_absolute_file_in_a_gitignored_dir_with_its_own_config_is_checked() {
    let o = outside();
    write(o.repo.path(), "gen/pkg/pyproject.toml", OWN_CONFIG);
    write(o.repo.path(), "gen/pkg/x.py", KNR001_CHAIN);
    let file = absolute(o.repo.path(), "gen/pkg/x.py");

    let output = check_in(o.cwd.path(), &[&file]);

    assert_checked(&output);
}

#[test]
fn force_exclude_skips_an_absolute_file_in_a_hidden_dir_of_another_repo() {
    let o = outside();
    write(o.repo.path(), ".hidden/pkg/pyproject.toml", OWN_CONFIG);
    write(o.repo.path(), ".hidden/pkg/x.py", KNR001_CHAIN);
    let file = absolute(o.repo.path(), ".hidden/pkg/x.py");

    let output = check_in(o.cwd.path(), &["--force-exclude", &file]);

    assert_excluded(&output);
}

#[test]
fn without_force_exclude_an_absolute_file_in_a_hidden_dir_of_another_repo_is_checked() {
    let o = outside();
    write(o.repo.path(), ".hidden/pkg/pyproject.toml", OWN_CONFIG);
    write(o.repo.path(), ".hidden/pkg/x.py", KNR001_CHAIN);
    let file = absolute(o.repo.path(), ".hidden/pkg/x.py");

    let output = check_in(o.cwd.path(), &[&file]);

    assert_checked(&output);
}

#[test]
fn force_exclude_skips_an_absolute_file_in_a_hidden_dir_outside_any_repo() {
    let cwd = temp_dir();
    let other = temp_dir();
    write(other.path(), ".cache/x.py", KNR001_CHAIN);
    let file = absolute(other.path(), ".cache/x.py");

    let output = check_in(cwd.path(), &["--force-exclude", &file]);

    assert_excluded(&output);
}

#[test]
fn without_force_exclude_an_absolute_file_in_a_hidden_dir_outside_any_repo_is_checked() {
    let cwd = temp_dir();
    let other = temp_dir();
    write(other.path(), ".cache/x.py", KNR001_CHAIN);
    let file = absolute(other.path(), ".cache/x.py");

    let output = check_in(cwd.path(), &[&file]);

    assert_checked(&output);
}

#[test]
fn force_exclude_skips_an_absolute_file_in_a_dir_excluded_by_the_other_repos_config() {
    let o = outside();
    write(
        o.repo.path(),
        "knar.toml",
        "extend-exclude = [\"generated\"]\n",
    );
    write(o.repo.path(), "generated/pkg/pyproject.toml", OWN_CONFIG);
    write(o.repo.path(), "generated/pkg/x.py", KNR001_CHAIN);
    let file = absolute(o.repo.path(), "generated/pkg/x.py");

    let output = check_in(o.cwd.path(), &["--force-exclude", &file]);

    assert_excluded(&output);
}

#[test]
fn without_force_exclude_an_absolute_file_in_a_dir_excluded_by_the_other_repos_config_is_checked() {
    let o = outside();
    write(
        o.repo.path(),
        "knar.toml",
        "extend-exclude = [\"generated\"]\n",
    );
    write(o.repo.path(), "generated/pkg/pyproject.toml", OWN_CONFIG);
    write(o.repo.path(), "generated/pkg/x.py", KNR001_CHAIN);
    let file = absolute(o.repo.path(), "generated/pkg/x.py");

    let output = check_in(o.cwd.path(), &[&file]);

    assert_checked(&output);
}

#[test]
fn force_exclude_still_checks_an_absolute_file_outside_the_ignored_dirs() {
    let o = outside();
    write(o.repo.path(), "src/x.py", KNR001_CHAIN);
    let file = absolute(o.repo.path(), "src/x.py");

    let output = check_in(o.cwd.path(), &["--force-exclude", &file]);

    assert_checked(&output);
}

#[test]
fn force_exclude_still_checks_an_absolute_file_in_a_plain_dir_outside_any_repo() {
    let cwd = temp_dir();
    let other = temp_dir();
    write(other.path(), "src/x.py", KNR001_CHAIN);
    let file = absolute(other.path(), "src/x.py");

    let output = check_in(cwd.path(), &["--force-exclude", &file]);

    assert_checked(&output);
}
