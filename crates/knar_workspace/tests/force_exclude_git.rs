//! `--force-exclude` and `.git/info/exclude`: a named file that a directory walk skips because of
//! the repository's own exclude file is force-excluded too.

use std::fs;
use std::path::{Path, PathBuf};

use knar_workspace::{Discovered, Resolver, discover_with};
use tempfile::TempDir;

/// A temporary directory. The default `tempdir()` name starts with a dot, which would look hidden,
/// so the prefix is set.
fn project() -> TempDir {
    tempfile::Builder::new()
        .prefix("knar-discovery-")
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

/// Turns `root` into a git repository by hand, with `exclude` as its `.git/info/exclude`.
fn git_repository(root: &Path, exclude: &str) {
    write(root, ".git/HEAD", "ref: refs/heads/main\n");
    fs::create_dir_all(root.join(".git/objects")).expect("create the object directory");
    fs::create_dir_all(root.join(".git/refs")).expect("create the refs directory");
    write(root, ".git/info/exclude", exclude);
}

fn run(paths: &[PathBuf], force_exclude: bool) -> Discovered {
    discover_with(paths, &Resolver::default(), force_exclude).expect("discovery succeeds")
}

fn sorted(mut paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths.sort();
    paths
}

// `.git/info/exclude`

#[test]
fn a_walk_skips_a_file_matched_by_git_info_exclude() {
    let tmp = project();
    let root = tmp.path();
    git_repository(root, "private.py\n");
    let keep = write(root, "keep.py", "");
    write(root, "private.py", "");

    let discovered = run(&[root.to_path_buf()], false);
    assert_eq!(discovered.files, vec![keep]);
}

#[test]
fn force_exclude_drops_a_named_file_matched_by_git_info_exclude() {
    let tmp = project();
    let root = tmp.path();
    git_repository(root, "private.py\n");
    let keep = write(root, "keep.py", "");
    let private = write(root, "private.py", "");

    let discovered = run(&[private.clone(), keep.clone()], true);
    assert_eq!(discovered.files, vec![keep]);
    assert_eq!(discovered.excluded, vec![private]);
    assert!(discovered.errors.is_empty(), "{:?}", discovered.errors);
}

#[test]
fn a_walk_skips_a_nested_file_matched_by_an_anchored_git_info_exclude_pattern() {
    let tmp = project();
    let root = tmp.path();
    git_repository(root, "/pkg/secret.py\n");
    let keep = write(root, "pkg/keep.py", "");
    let other = write(root, "other/secret.py", "");
    write(root, "pkg/secret.py", "");

    let discovered = run(&[root.to_path_buf()], false);
    assert_eq!(discovered.files, sorted(vec![keep, other]));
}

#[test]
fn force_exclude_drops_a_nested_named_file_matched_by_an_anchored_git_info_exclude_pattern() {
    let tmp = project();
    let root = tmp.path();
    git_repository(root, "/pkg/secret.py\n");
    let keep = write(root, "pkg/keep.py", "");
    let other = write(root, "other/secret.py", "");
    let secret = write(root, "pkg/secret.py", "");

    let discovered = run(&[secret.clone(), keep.clone(), other.clone()], true);
    assert_eq!(discovered.files, sorted(vec![keep, other]));
    assert_eq!(discovered.excluded, vec![secret]);
    assert!(discovered.errors.is_empty(), "{:?}", discovered.errors);
}

#[test]
fn a_named_file_matched_by_git_info_exclude_is_found_without_force_exclude() {
    let tmp = project();
    let root = tmp.path();
    git_repository(root, "private.py\n/pkg/secret.py\n");
    let private = write(root, "private.py", "");
    let secret = write(root, "pkg/secret.py", "");

    let discovered = run(&[private.clone(), secret.clone()], false);
    assert_eq!(discovered.files, sorted(vec![private, secret]));
    assert!(discovered.excluded.is_empty(), "{:?}", discovered.excluded);
}

// Paths above the project do not count as project paths

#[test]
fn a_walk_of_a_root_below_a_build_directory_finds_its_files_without_a_config() {
    let tmp = project();
    let proj = tmp.path().join("build").join("proj");
    let file = write(&proj, "a.py", "");

    let discovered = run(std::slice::from_ref(&proj), false);
    assert_eq!(discovered.files, vec![file]);
}

#[test]
fn force_exclude_keeps_a_named_file_below_a_build_directory_without_a_config() {
    let tmp = project();
    let proj = tmp.path().join("build").join("proj");
    let file = write(&proj, "a.py", "");

    let discovered = run(std::slice::from_ref(&file), true);
    assert_eq!(discovered.files, vec![file]);
    assert!(discovered.excluded.is_empty(), "{:?}", discovered.excluded);
    assert!(discovered.errors.is_empty(), "{:?}", discovered.errors);
}
