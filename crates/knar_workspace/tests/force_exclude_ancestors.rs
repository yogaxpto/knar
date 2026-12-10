//! `--force-exclude` and ancestors: a named file is excluded when it, or any directory above it
//! below the base, would be skipped by a walk, whatever directory holds the governing config.
//!
//! The temporary directories live outside the working directory of the test process, so the base
//! is the git root of the file, or the filesystem root when there is no repository.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use knar_workspace::{Discovered, Resolver, discover_with};
use tempfile::TempDir;

/// A config that sets nothing about `exclude`.
const NO_EXCLUDE_KEY: &str = "ignore = []\n";

/// The two kinds of nested config: the file name and a content that holds a knar table.
const CONFIGS: [(&str, &str); 2] = [
    ("pyproject.toml", "[tool.knar]\n"),
    ("knar.toml", NO_EXCLUDE_KEY),
];

/// A temporary directory. The default `tempdir()` name starts with a dot, which would look hidden,
/// so the prefix is set.
fn project() -> TempDir {
    tempfile::Builder::new()
        .prefix("knar-force-")
        .tempdir()
        .expect("create a temporary directory")
}

fn write(root: &Path, relative: &str, content: &str) -> PathBuf {
    let path = root.join(relative);
    let parent = path.parent().expect("a file path has a parent");
    fs::create_dir_all(parent).expect("create parent directories");
    fs::write(&path, content).expect("write a file");
    path
}

/// Turns `root` into a git repository by hand.
fn git_repository(root: &Path) {
    write(root, ".git/HEAD", "ref: refs/heads/main\n");
    fs::create_dir_all(root.join(".git/objects")).expect("create the object directory");
    fs::create_dir_all(root.join(".git/refs")).expect("create the refs directory");
}

/// Turns `root` into a repository with the real `git init`.
fn git_init(root: &Path) {
    fs::create_dir_all(root).expect("create the repository directory");
    let status = Command::new("git")
        .args(["init", "-q"])
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .status()
        .expect("git runs");
    assert!(status.success(), "git init failed");
}

fn run(paths: &[PathBuf], force_exclude: bool) -> Discovered {
    discover_with(paths, &Resolver::default(), force_exclude).expect("discovery succeeds")
}

/// Asserts that `file` is excluded with `--force-exclude` and found without it.
fn assert_excluded_only_with_force_exclude(file: &Path, label: &str) {
    let forced = run(std::slice::from_ref(&file.to_path_buf()), true);
    assert!(forced.files.is_empty(), "{label}: {:?}", forced.files);
    assert_eq!(
        forced.excluded,
        vec![file.to_path_buf()],
        "{label}: excluded"
    );
    assert!(forced.errors.is_empty(), "{label}: {:?}", forced.errors);

    let plain = run(std::slice::from_ref(&file.to_path_buf()), false);
    assert_eq!(plain.files, vec![file.to_path_buf()], "{label}: control");
    assert!(plain.excluded.is_empty(), "{label}: {:?}", plain.excluded);
}

/// Asserts that `file` is found with `--force-exclude`.
fn assert_found_with_force_exclude(file: &Path, label: &str) {
    let forced = run(std::slice::from_ref(&file.to_path_buf()), true);
    assert_eq!(forced.files, vec![file.to_path_buf()], "{label}");
    assert!(forced.excluded.is_empty(), "{label}: {:?}", forced.excluded);
    assert!(forced.errors.is_empty(), "{label}: {:?}", forced.errors);
}

// Ancestors skipped by an ignore file

#[test]
fn force_exclude_drops_a_file_in_a_gitignored_dir_that_holds_its_own_config() {
    for (config, content) in CONFIGS {
        let tmp = project();
        let root = tmp.path();
        git_repository(root);
        write(root, ".gitignore", "vendor/\n");
        write(root, &format!("vendor/pkg/{config}"), content);
        let file = write(root, "vendor/pkg/x.py", "");

        assert_excluded_only_with_force_exclude(&file, config);
    }
}

#[test]
fn a_walk_of_the_repository_skips_a_gitignored_dir_that_holds_its_own_config() {
    let tmp = project();
    let root = tmp.path();
    git_repository(root);
    write(root, ".gitignore", "vendor/\n");
    write(root, "vendor/pkg/pyproject.toml", "[tool.knar]\n");
    write(root, "vendor/pkg/x.py", "");
    let keep = write(root, "keep.py", "");

    let discovered = run(&[root.to_path_buf()], false);
    assert_eq!(discovered.files, vec![keep]);
}

#[test]
fn force_exclude_drops_a_file_in_a_dir_ignored_by_an_ignore_file_that_holds_its_own_config() {
    for (config, content) in CONFIGS {
        let tmp = project();
        let root = tmp.path();
        git_repository(root);
        write(root, ".ignore", "private/\n");
        write(root, &format!("private/pkg/{config}"), content);
        let file = write(root, "private/pkg/x.py", "");

        assert_excluded_only_with_force_exclude(&file, config);
    }
}

#[test]
fn force_exclude_drops_a_file_in_a_dir_ignored_by_git_info_exclude_that_holds_its_own_config() {
    let tmp = project();
    let root = tmp.path();
    git_repository(root);
    write(root, ".git/info/exclude", "local/\n");
    write(root, "local/pkg/knar.toml", NO_EXCLUDE_KEY);
    let file = write(root, "local/pkg/x.py", "");

    assert_excluded_only_with_force_exclude(&file, "info/exclude");
}

// Hidden ancestors

#[test]
fn force_exclude_drops_a_file_in_a_hidden_dir_that_holds_its_own_config() {
    for (config, content) in CONFIGS {
        let tmp = project();
        let root = tmp.path();
        git_repository(root);
        write(root, &format!(".hidden/pkg/{config}"), content);
        let file = write(root, ".hidden/pkg/x.py", "");

        assert_excluded_only_with_force_exclude(&file, config);
    }
}

#[test]
fn force_exclude_drops_a_file_in_a_hidden_dir_with_its_own_config_below_a_nested_dir() {
    let tmp = project();
    let root = tmp.path();
    git_repository(root);
    write(root, "knar.toml", NO_EXCLUDE_KEY);
    write(root, "pkg/.cache/deep/knar.toml", NO_EXCLUDE_KEY);
    let file = write(root, "pkg/.cache/deep/x.py", "");

    assert_excluded_only_with_force_exclude(&file, "nested hidden dir");
}

// Ancestors skipped by the outer config

#[test]
fn force_exclude_drops_a_file_in_a_dir_that_the_outer_extend_exclude_skips() {
    let tmp = project();
    let root = tmp.path();
    git_repository(root);
    write(root, "knar.toml", "extend-exclude = [\"gen\"]\n");
    write(root, "gen/sub/knar.toml", NO_EXCLUDE_KEY);
    let file = write(root, "gen/sub/x.py", "");

    assert_excluded_only_with_force_exclude(&file, "extend-exclude");
}

#[test]
fn force_exclude_drops_a_file_in_a_dir_that_the_outer_exclude_skips() {
    let tmp = project();
    let root = tmp.path();
    git_repository(root);
    write(root, "pyproject.toml", "[tool.knar]\nexclude = [\"gen\"]\n");
    write(root, "gen/sub/pyproject.toml", "[tool.knar]\n");
    let file = write(root, "gen/sub/x.py", "");

    assert_excluded_only_with_force_exclude(&file, "exclude");
}

#[test]
fn force_exclude_drops_a_file_in_a_default_excluded_dir_of_the_outer_config() {
    let tmp = project();
    let root = tmp.path();
    git_repository(root);
    write(root, "knar.toml", NO_EXCLUDE_KEY);
    write(root, "build/pkg/knar.toml", NO_EXCLUDE_KEY);
    let file = write(root, "build/pkg/x.py", "");

    assert_excluded_only_with_force_exclude(&file, "default names");
}

// No git repository

#[test]
fn without_a_repository_force_exclude_drops_a_file_in_a_hidden_dir_that_holds_its_own_config() {
    for (config, content) in CONFIGS {
        let tmp = project();
        let root = tmp.path();
        write(root, &format!(".cache/pkg/{config}"), content);
        let file = write(root, ".cache/pkg/x.py", "");

        assert_excluded_only_with_force_exclude(&file, config);
    }
}

#[test]
fn without_a_repository_force_exclude_drops_a_file_in_a_gitignored_dir_that_holds_its_own_config() {
    let tmp = project();
    let root = tmp.path();
    write(root, ".gitignore", "vendor/\n");
    write(root, "vendor/pkg/knar.toml", NO_EXCLUDE_KEY);
    let file = write(root, "vendor/pkg/x.py", "");

    assert_excluded_only_with_force_exclude(&file, "gitignore");
}

#[test]
fn without_a_repository_a_plain_path_with_its_own_config_is_found() {
    for (config, content) in CONFIGS {
        let tmp = project();
        let root = tmp.path();
        write(root, &format!("src/pkg/{config}"), content);
        let file = write(root, "src/pkg/x.py", "");

        assert_found_with_force_exclude(&file, config);
    }
}

// A repository inside a hidden directory: the base is the git root, the hidden dir is above it

#[test]
fn a_repository_inside_a_hidden_dir_is_found_with_force_exclude() {
    let tmp = project();
    let root = tmp.path();
    let repo = root.join(".workspace/proj");
    git_init(&repo);
    write(&repo, "knar.toml", NO_EXCLUDE_KEY);
    let file = write(&repo, "a.py", "");
    let deep = write(&repo, "pkg/b.py", "");

    assert_found_with_force_exclude(&file, "top");
    assert_found_with_force_exclude(&deep, "nested");
}

// Controls

#[test]
fn a_nested_config_dir_that_nothing_skips_is_found_with_force_exclude() {
    for (config, content) in CONFIGS {
        let tmp = project();
        let root = tmp.path();
        git_repository(root);
        write(root, ".gitignore", "vendor/\n");
        write(root, "knar.toml", "extend-exclude = [\"gen\"]\n");
        write(root, &format!("src/pkg/{config}"), content);
        let file = write(root, "src/pkg/x.py", "");

        assert_found_with_force_exclude(&file, config);
    }
}

#[test]
fn a_whitelisted_ancestor_that_holds_its_own_config_is_found_with_force_exclude() {
    let tmp = project();
    let root = tmp.path();
    git_repository(root);
    write(root, ".gitignore", "vendor/*\n!vendor/keep/\n");
    write(root, "vendor/keep/pkg/knar.toml", NO_EXCLUDE_KEY);
    let file = write(root, "vendor/keep/pkg/x.py", "");

    assert_found_with_force_exclude(&file, "whitelisted");
}

#[test]
fn a_sibling_of_a_whitelisted_ancestor_is_force_excluded() {
    let tmp = project();
    let root = tmp.path();
    git_repository(root);
    write(root, ".gitignore", "vendor/*\n!vendor/keep/\n");
    write(root, "vendor/other/pkg/knar.toml", NO_EXCLUDE_KEY);
    let file = write(root, "vendor/other/pkg/x.py", "");

    assert_excluded_only_with_force_exclude(&file, "sibling");
}

#[test]
fn force_exclude_splits_named_files_by_their_ancestors() {
    let tmp = project();
    let root = tmp.path();
    git_repository(root);
    write(root, ".gitignore", "vendor/\n");
    write(root, "vendor/pkg/knar.toml", NO_EXCLUDE_KEY);
    write(root, "src/pkg/knar.toml", NO_EXCLUDE_KEY);
    let vendored = write(root, "vendor/pkg/x.py", "");
    let hidden = write(root, ".hidden/y.py", "");
    let keep = write(root, "src/pkg/x.py", "");

    let discovered = run(&[vendored.clone(), hidden.clone(), keep.clone()], true);
    assert_eq!(discovered.files, vec![keep]);
    let mut excluded = vec![vendored, hidden];
    excluded.sort();
    assert_eq!(discovered.excluded, excluded);
    assert!(discovered.errors.is_empty(), "{:?}", discovered.errors);
}
