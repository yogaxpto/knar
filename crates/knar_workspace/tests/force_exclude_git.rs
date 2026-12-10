//! `--force-exclude` and `.git/info/exclude`: a named file that a directory walk skips because of
//! the repository's own exclude file is force-excluded too.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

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

// Linked worktrees: `.git` is a file and `info/exclude` lives in the common directory

/// Runs `git` in `dir` without the user's or the system's configuration; fails the test on error.
fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A real repository `main` with one commit, its `.git/info/exclude` set to `exclude`, and a linked
/// worktree `wt` beside it. Returns `(main, wt)`.
fn repository_with_worktree(tmp: &Path, exclude: &str) -> (PathBuf, PathBuf) {
    let main = tmp.join("main");
    let worktree = tmp.join("wt");
    fs::create_dir_all(&main).expect("create the repository directory");
    git(&main, &["init", "-q"]);
    git(&main, &["commit", "-q", "--allow-empty", "-m", "init"]);
    git(&main, &["worktree", "add", "-q", "-b", "linked", "../wt"]);
    write(&main, ".git/info/exclude", exclude);
    (main, worktree)
}

#[test]
fn a_walk_of_a_worktree_skips_the_entries_matched_by_the_common_info_exclude() {
    let tmp = project();
    let (_, worktree) = repository_with_worktree(tmp.path(), "generated.py\nskipdir/\n");
    let keep = write(&worktree, "keep.py", "");
    write(&worktree, "generated.py", "");
    write(&worktree, "skipdir/a.py", "");

    let discovered = run(std::slice::from_ref(&worktree), false);
    assert_eq!(discovered.files, vec![keep]);
}

#[test]
fn force_exclude_drops_named_files_matched_by_the_common_info_exclude_in_a_worktree() {
    let tmp = project();
    let (_, worktree) = repository_with_worktree(tmp.path(), "generated.py\nskipdir/\n");
    let generated = write(&worktree, "generated.py", "");
    let in_dir = write(&worktree, "skipdir/a.py", "");
    let keep = write(&worktree, "keep.py", "");

    let discovered = run(&[generated.clone(), in_dir.clone(), keep.clone()], true);
    assert_eq!(discovered.files, vec![keep]);
    let mut excluded = vec![generated, in_dir];
    excluded.sort();
    assert_eq!(discovered.excluded, excluded);
    assert!(discovered.errors.is_empty(), "{:?}", discovered.errors);
}

#[test]
fn named_files_matched_by_the_common_info_exclude_are_found_in_a_worktree_without_force_exclude() {
    let tmp = project();
    let (_, worktree) = repository_with_worktree(tmp.path(), "generated.py\nskipdir/\n");
    let generated = write(&worktree, "generated.py", "");
    let in_dir = write(&worktree, "skipdir/a.py", "");

    let discovered = run(&[generated.clone(), in_dir.clone()], false);
    let mut expected = vec![generated, in_dir];
    expected.sort();
    assert_eq!(discovered.files, expected);
    assert!(discovered.excluded.is_empty(), "{:?}", discovered.excluded);
}

#[test]
fn force_exclude_keeps_a_named_file_in_a_worktree_that_the_common_info_exclude_does_not_match() {
    let tmp = project();
    let (_, worktree) = repository_with_worktree(tmp.path(), "generated.py\nskipdir/\n");
    let keep = write(&worktree, "pkg/keep.py", "");
    let near_miss = write(&worktree, "generated_ok.py", "");

    let discovered = run(&[keep.clone(), near_miss.clone()], true);
    let mut expected = vec![keep, near_miss];
    expected.sort();
    assert_eq!(discovered.files, expected);
    assert!(discovered.excluded.is_empty(), "{:?}", discovered.excluded);
}

#[test]
fn force_exclude_follows_a_relative_gitdir_of_a_worktree() {
    let tmp = project();
    let (_, worktree) = repository_with_worktree(tmp.path(), "generated.py\nskipdir/\n");
    write(&worktree, ".git", "gitdir: ../main/.git/worktrees/wt\n");
    let generated = write(&worktree, "generated.py", "");
    let in_dir = write(&worktree, "skipdir/a.py", "");
    let keep = write(&worktree, "keep.py", "");

    let discovered = run(&[generated.clone(), in_dir.clone(), keep.clone()], true);
    assert_eq!(discovered.files, vec![keep]);
    let mut excluded = vec![generated, in_dir];
    excluded.sort();
    assert_eq!(discovered.excluded, excluded);
}

#[test]
fn force_exclude_still_honours_the_info_exclude_of_the_main_checkout_of_a_worktree_repository() {
    let tmp = project();
    let (main, _) = repository_with_worktree(tmp.path(), "generated.py\nskipdir/\n");
    let generated = write(&main, "generated.py", "");
    let keep = write(&main, "keep.py", "");

    let discovered = run(&[generated.clone(), keep.clone()], true);
    assert_eq!(discovered.files, vec![keep]);
    assert_eq!(discovered.excluded, vec![generated]);
}
