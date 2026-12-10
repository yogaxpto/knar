//! File discovery honouring `exclude` / `extend-exclude` and `--force-exclude`.

use std::fs;
use std::path::{Path, PathBuf};

use knar_workspace::{Discovered, Resolver, discover, discover_with};
use tempfile::TempDir;

/// The directories excluded by default, relative to the config's directory or below it.
const DEFAULT_EXCLUDED: [&str; 8] = [
    "build",
    "dist",
    "venv",
    "node_modules",
    "site-packages",
    "__pypackages__",
    "_build",
    "buck-out",
];

/// A config that sets nothing about `exclude`.
const NO_EXCLUDE_KEY: &str = "ignore = []\n";

/// A temporary project root. The default `tempdir()` name starts with a dot, which would look
/// hidden, so the prefix is set.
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

fn sorted(mut paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths.sort();
    paths
}

/// Discovery of `paths` with the default resolver.
fn run(paths: &[PathBuf], force_exclude: bool) -> Discovered {
    discover_with(paths, &Resolver::default(), force_exclude).expect("discovery succeeds")
}

/// The files found by walking `paths`, without force-exclude.
fn found(paths: &[PathBuf]) -> Vec<PathBuf> {
    run(paths, false).files
}

/// Writes `keep.py` and, for every default-excluded name, one file directly below the root and one
/// three levels down. Returns the kept file and the files that default excludes skip.
fn default_tree(root: &Path) -> (PathBuf, Vec<PathBuf>) {
    let keep = write(root, "keep.py", "");
    let mut skipped = Vec::new();
    for name in DEFAULT_EXCLUDED {
        skipped.push(write(root, &format!("{name}/top.py"), ""));
        skipped.push(write(root, &format!("pkg/sub/{name}/deep.py"), ""));
    }
    (keep, skipped)
}

// Default excludes

#[test]
fn walk_skips_default_excluded_dirs_at_any_depth_without_a_config() {
    let tmp = project();
    let root = tmp.path();
    let (keep, _) = default_tree(root);

    assert_eq!(found(&[root.to_path_buf()]), vec![keep]);
}

#[test]
fn plain_discover_skips_default_excluded_dirs() {
    let tmp = project();
    let root = tmp.path();
    let (keep, _) = default_tree(root);

    let discovered = discover(&[root.to_path_buf()]).expect("discovery succeeds");
    assert_eq!(discovered.files, vec![keep]);
    assert!(discovered.errors.is_empty(), "{:?}", discovered.errors);
}

#[test]
fn walk_skips_default_excluded_dirs_with_a_knar_toml_lacking_exclude() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", NO_EXCLUDE_KEY);
    let (keep, _) = default_tree(root);

    assert_eq!(found(&[root.to_path_buf()]), vec![keep]);
}

#[test]
fn walk_skips_default_excluded_dirs_with_a_tool_knar_table_lacking_exclude() {
    let tmp = project();
    let root = tmp.path();
    write(root, "pyproject.toml", "[tool.knar]\nignore = []\n");
    let (keep, _) = default_tree(root);

    assert_eq!(found(&[root.to_path_buf()]), vec![keep]);
}

#[test]
fn walk_skips_default_excluded_dirs_with_a_pyproject_without_a_knar_table() {
    let tmp = project();
    let root = tmp.path();
    write(root, "pyproject.toml", "[project]\nname = \"demo\"\n");
    let (keep, _) = default_tree(root);

    assert_eq!(found(&[root.to_path_buf()]), vec![keep]);
}

#[test]
fn a_file_merely_named_like_a_default_excluded_dir_is_found() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", NO_EXCLUDE_KEY);
    let build_py = write(root, "build.py", "");
    let dist_py = write(root, "pkg/dist.py", "");
    let prefixed = write(root, "builder/x.py", "");

    assert_eq!(
        found(&[root.to_path_buf()]),
        sorted(vec![build_py, dist_py, prefixed])
    );
}

// `exclude` and `extend-exclude`

#[test]
fn empty_exclude_in_knar_toml_brings_the_default_dirs_back() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", "exclude = []\n");
    let (keep, skipped) = default_tree(root);

    let mut expected = skipped;
    expected.push(keep);
    assert_eq!(found(&[root.to_path_buf()]), sorted(expected));
}

#[test]
fn empty_exclude_in_tool_knar_brings_the_default_dirs_back() {
    let tmp = project();
    let root = tmp.path();
    write(root, "pyproject.toml", "[tool.knar]\nexclude = []\n");
    let (keep, skipped) = default_tree(root);

    let mut expected = skipped;
    expected.push(keep);
    assert_eq!(found(&[root.to_path_buf()]), sorted(expected));
}

#[test]
fn exclude_replaces_the_defaults() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", "exclude = [\"generated\"]\n");
    let keep = write(root, "keep.py", "");
    let built = write(root, "build/b.py", "");
    let modules = write(root, "pkg/node_modules/n.py", "");
    write(root, "generated/g.py", "");
    write(root, "pkg/generated/h.py", "");

    assert_eq!(
        found(&[root.to_path_buf()]),
        sorted(vec![keep, built, modules])
    );
}

#[test]
fn exclude_replaces_the_defaults_in_tool_knar() {
    let tmp = project();
    let root = tmp.path();
    write(
        root,
        "pyproject.toml",
        "[tool.knar]\nexclude = [\"generated\"]\n",
    );
    let keep = write(root, "keep.py", "");
    let built = write(root, "build/b.py", "");
    write(root, "generated/g.py", "");

    assert_eq!(found(&[root.to_path_buf()]), sorted(vec![keep, built]));
}

#[test]
fn extend_exclude_adds_to_the_defaults() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", "extend-exclude = [\"generated\"]\n");
    let keep = write(root, "keep.py", "");
    write(root, "build/b.py", "");
    write(root, "generated/g.py", "");
    write(root, "pkg/generated/h.py", "");

    assert_eq!(found(&[root.to_path_buf()]), vec![keep]);
}

#[test]
fn extend_exclude_adds_to_the_defaults_in_tool_knar() {
    let tmp = project();
    let root = tmp.path();
    write(
        root,
        "pyproject.toml",
        "[tool.knar]\nextend-exclude = [\"generated\"]\n",
    );
    let keep = write(root, "keep.py", "");
    write(root, "dist/d.py", "");
    write(root, "generated/g.py", "");

    assert_eq!(found(&[root.to_path_buf()]), vec![keep]);
}

#[test]
fn extend_exclude_adds_to_an_explicit_exclude() {
    let tmp = project();
    let root = tmp.path();
    write(
        root,
        "knar.toml",
        "exclude = [\"generated\"]\nextend-exclude = [\"vendored\"]\n",
    );
    let keep = write(root, "keep.py", "");
    let built = write(root, "build/b.py", "");
    write(root, "generated/g.py", "");
    write(root, "vendored/v.py", "");

    assert_eq!(found(&[root.to_path_buf()]), sorted(vec![keep, built]));
}

#[test]
fn file_patterns_skip_files() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", "exclude = [\"*_pb2.py\"]\n");
    let keep = write(root, "keep.py", "");
    let stub = write(root, "api_pb2.pyi", "");
    write(root, "api_pb2.py", "");
    write(root, "pkg/deep/service_pb2.py", "");

    assert_eq!(found(&[root.to_path_buf()]), sorted(vec![keep, stub]));
}

#[test]
fn anchored_pattern_is_relative_to_the_config_dir() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", "exclude = [\"/scripts\"]\n");
    let keep = write(root, "keep.py", "");
    let nested = write(root, "pkg/scripts/s.py", "");
    write(root, "scripts/top.py", "");
    write(root, "scripts/sub/deep.py", "");

    assert_eq!(found(&[root.to_path_buf()]), sorted(vec![keep, nested]));
}

#[test]
fn anchored_pattern_is_relative_to_the_config_dir_not_the_walk_root() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", "exclude = [\"/scripts\"]\n");
    // Walking `pkg` must not make `/scripts` mean `pkg/scripts`.
    let kept = write(root, "pkg/scripts/s.py", "");
    let sibling = write(root, "pkg/a.py", "");

    assert_eq!(found(&[root.join("pkg")]), sorted(vec![kept, sibling]));
}

#[test]
fn nested_config_exclude_governs_below_it() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", NO_EXCLUDE_KEY);
    write(root, "sub/knar.toml", "exclude = []\n");
    let keep = write(root, "keep.py", "");
    let sub_keep = write(root, "sub/keep.py", "");
    let sub_build = write(root, "sub/build/b.py", "");
    let sub_deep = write(root, "sub/pkg/dist/d.py", "");
    write(root, "build/top.py", "");

    assert_eq!(
        found(&[root.to_path_buf()]),
        sorted(vec![keep, sub_keep, sub_build, sub_deep])
    );
}

#[test]
fn nested_config_exclude_replaces_the_outer_exclude_below_it() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", "exclude = []\n");
    write(root, "sub/knar.toml", "exclude = [\"generated\"]\n");
    let top_generated = write(root, "generated/g.py", "");
    let top_build = write(root, "build/b.py", "");
    let sub_build = write(root, "sub/build/b.py", "");
    let sub_keep = write(root, "sub/keep.py", "");
    write(root, "sub/generated/g.py", "");

    assert_eq!(
        found(&[root.to_path_buf()]),
        sorted(vec![top_generated, top_build, sub_build, sub_keep])
    );
}

#[test]
fn nested_config_anchored_pattern_is_relative_to_the_nested_config_dir() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", NO_EXCLUDE_KEY);
    write(root, "sub/knar.toml", "exclude = [\"/scripts\"]\n");
    let top_scripts = write(root, "scripts/s.py", "");
    let sub_other = write(root, "sub/pkg/scripts/s.py", "");
    write(root, "sub/scripts/s.py", "");

    assert_eq!(
        found(&[root.to_path_buf()]),
        sorted(vec![top_scripts, sub_other])
    );
}

#[test]
fn nested_pyproject_config_exclude_governs_below_it() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", NO_EXCLUDE_KEY);
    write(
        root,
        "sub/pyproject.toml",
        "[tool.knar]\nextend-exclude = [\"generated\"]\n",
    );
    let top_generated = write(root, "generated/g.py", "");
    write(root, "sub/generated/g.py", "");
    write(root, "sub/build/b.py", "");
    let sub_keep = write(root, "sub/keep.py", "");

    assert_eq!(
        found(&[root.to_path_buf()]),
        sorted(vec![top_generated, sub_keep])
    );
}

// Hidden entries and ignore files stay skipped

#[test]
fn hidden_entries_stay_skipped_with_a_config() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", "exclude = []\n");
    let keep = write(root, "keep.py", "");
    write(root, ".venv/lib/site.py", "");
    write(root, "pkg/.cache/y.py", "");
    write(root, ".secret.py", "");
    write(root, "pkg/.stub.pyi", "");

    assert_eq!(found(&[root.to_path_buf()]), vec![keep]);
}

#[test]
fn gitignore_and_ignore_files_stay_honoured_with_a_config() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", "exclude = []\n");
    write(root, ".gitignore", "git_ignored.py\ngit_dir/\n");
    write(root, ".ignore", "plain_ignored.py\nplain_dir/\n");
    let keep = write(root, "keep.py", "");
    let built = write(root, "build/b.py", "");
    write(root, "git_ignored.py", "");
    write(root, "git_dir/g.py", "");
    write(root, "plain_ignored.py", "");
    write(root, "plain_dir/p.py", "");

    assert_eq!(found(&[root.to_path_buf()]), sorted(vec![keep, built]));
}

// Named files

#[test]
fn named_file_in_a_default_excluded_dir_is_found_without_force_exclude() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", NO_EXCLUDE_KEY);
    let file = write(root, "build/gen.py", "");

    let discovered = run(std::slice::from_ref(&file), false);
    assert_eq!(discovered.files, vec![file.clone()]);
    assert!(discovered.excluded.is_empty(), "{:?}", discovered.excluded);

    let plain = discover(std::slice::from_ref(&file)).expect("discovery succeeds");
    assert_eq!(plain.files, vec![file]);
}

#[test]
fn named_file_matching_extend_exclude_is_found_without_force_exclude() {
    let tmp = project();
    let root = tmp.path();
    write(
        root,
        "knar.toml",
        "extend-exclude = [\"generated\", \"*_pb2.py\"]\n",
    );
    let in_dir = write(root, "generated/g.py", "");
    let pattern = write(root, "api_pb2.py", "");

    let discovered = run(&[in_dir.clone(), pattern.clone()], false);
    assert_eq!(discovered.files, sorted(vec![in_dir, pattern]));
    assert!(discovered.excluded.is_empty(), "{:?}", discovered.excluded);
}

#[test]
fn force_exclude_drops_a_named_file_in_a_default_excluded_dir() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", NO_EXCLUDE_KEY);
    let top = write(root, "build/gen.py", "");
    let deep = write(root, "pkg/node_modules/m.py", "");

    let discovered = run(&[top.clone(), deep.clone()], true);
    assert!(discovered.files.is_empty(), "{:?}", discovered.files);
    assert_eq!(sorted(discovered.excluded), sorted(vec![top, deep]));
    assert!(discovered.errors.is_empty(), "{:?}", discovered.errors);
}

#[test]
fn force_exclude_drops_a_named_file_in_a_default_excluded_dir_in_tool_knar() {
    let tmp = project();
    let root = tmp.path();
    write(root, "pyproject.toml", "[tool.knar]\nignore = []\n");
    let file = write(root, "dist/d.py", "");

    let discovered = run(std::slice::from_ref(&file), true);
    assert!(discovered.files.is_empty(), "{:?}", discovered.files);
    assert_eq!(discovered.excluded, vec![file]);
}

#[test]
fn force_exclude_drops_a_named_file_matching_exclude_or_extend_exclude() {
    let tmp = project();
    let root = tmp.path();
    write(
        root,
        "knar.toml",
        "extend-exclude = [\"generated\", \"*_pb2.py\", \"/scripts\"]\n",
    );
    let in_dir = write(root, "pkg/generated/g.py", "");
    let pattern = write(root, "api_pb2.py", "");
    let anchored = write(root, "scripts/s.py", "");

    let discovered = run(&[in_dir.clone(), pattern.clone(), anchored.clone()], true);
    assert!(discovered.files.is_empty(), "{:?}", discovered.files);
    assert_eq!(
        sorted(discovered.excluded),
        sorted(vec![in_dir, pattern, anchored])
    );
}

#[test]
fn force_exclude_follows_exclude_when_it_replaces_the_defaults() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", "exclude = [\"generated\"]\n");
    let built = write(root, "build/b.py", "");
    let generated = write(root, "generated/g.py", "");

    let discovered = run(&[built.clone(), generated.clone()], true);
    assert_eq!(discovered.files, vec![built]);
    assert_eq!(discovered.excluded, vec![generated]);
}

#[test]
fn force_exclude_follows_the_nearest_config() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", NO_EXCLUDE_KEY);
    write(root, "sub/knar.toml", "exclude = []\n");
    let outer = write(root, "build/b.py", "");
    let inner = write(root, "sub/build/b.py", "");

    let discovered = run(&[outer.clone(), inner.clone()], true);
    assert_eq!(discovered.files, vec![inner]);
    assert_eq!(discovered.excluded, vec![outer]);
}

#[test]
fn force_exclude_drops_a_named_file_matched_by_gitignore_outside_a_git_repository() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", NO_EXCLUDE_KEY);
    write(root, ".gitignore", "ignored.py\ngen/\n");
    write(root, "pkg/.gitignore", "local.py\n");
    let ignored = write(root, "ignored.py", "");
    let in_dir = write(root, "gen/g.py", "");
    let nested = write(root, "pkg/local.py", "");
    let keep = write(root, "pkg/keep.py", "");

    let discovered = run(
        &[
            ignored.clone(),
            in_dir.clone(),
            nested.clone(),
            keep.clone(),
        ],
        true,
    );
    assert_eq!(discovered.files, vec![keep]);
    assert_eq!(
        sorted(discovered.excluded),
        sorted(vec![ignored, in_dir, nested])
    );
}

#[test]
fn force_exclude_drops_a_named_file_matched_by_an_ignore_file() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", NO_EXCLUDE_KEY);
    write(root, ".ignore", "ignored.py\ngen/\n");
    let ignored = write(root, "ignored.py", "");
    let in_dir = write(root, "gen/g.py", "");
    let keep = write(root, "keep.py", "");

    let discovered = run(&[ignored.clone(), in_dir.clone(), keep.clone()], true);
    assert_eq!(discovered.files, vec![keep]);
    assert_eq!(sorted(discovered.excluded), sorted(vec![ignored, in_dir]));
}

#[test]
fn named_gitignored_and_ignored_files_are_found_without_force_exclude() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", NO_EXCLUDE_KEY);
    write(root, ".gitignore", "git_ignored.py\n");
    write(root, ".ignore", "plain_ignored.py\n");
    let git_ignored = write(root, "git_ignored.py", "");
    let plain_ignored = write(root, "plain_ignored.py", "");

    let discovered = run(&[git_ignored.clone(), plain_ignored.clone()], false);
    assert_eq!(discovered.files, sorted(vec![git_ignored, plain_ignored]));
    assert!(discovered.excluded.is_empty(), "{:?}", discovered.excluded);
}

#[test]
fn force_exclude_drops_a_named_hidden_file() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", NO_EXCLUDE_KEY);
    let top = write(root, ".secret.py", "");
    let nested = write(root, "pkg/.stub.pyi", "");

    let discovered = run(&[top.clone(), nested.clone()], true);
    assert!(discovered.files.is_empty(), "{:?}", discovered.files);
    assert_eq!(sorted(discovered.excluded), sorted(vec![top, nested]));
}

#[test]
fn force_exclude_drops_a_named_file_under_a_hidden_dir() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", NO_EXCLUDE_KEY);
    let top = write(root, ".venv/x.py", "");
    let deep = write(root, "pkg/.cache/sub/y.py", "");

    let discovered = run(&[top.clone(), deep.clone()], true);
    assert!(discovered.files.is_empty(), "{:?}", discovered.files);
    assert_eq!(sorted(discovered.excluded), sorted(vec![top, deep]));
}

#[test]
fn named_hidden_file_and_file_under_a_hidden_dir_are_found_without_force_exclude() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", NO_EXCLUDE_KEY);
    let hidden = write(root, ".secret.py", "");
    let under_hidden = write(root, ".venv/x.py", "");

    let discovered = run(&[hidden.clone(), under_hidden.clone()], false);
    assert_eq!(discovered.files, sorted(vec![hidden, under_hidden]));
    assert!(discovered.excluded.is_empty(), "{:?}", discovered.excluded);
}

#[test]
fn without_a_repository_a_hidden_dir_above_the_config_dir_force_excludes_a_named_file() {
    let tmp = project();
    let root = tmp.path();
    write(root, ".workspace/proj/knar.toml", NO_EXCLUDE_KEY);
    let file = write(root, ".workspace/proj/a.py", "");
    let deep = write(root, ".workspace/proj/pkg/b.py", "");

    let discovered = run(&[file.clone(), deep.clone()], true);
    assert!(discovered.files.is_empty(), "{:?}", discovered.files);
    assert_eq!(discovered.excluded, sorted(vec![file, deep]));
}

#[test]
fn a_named_file_that_nothing_excludes_stays_found_with_force_exclude() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", "extend-exclude = [\"generated\"]\n");
    write(root, ".gitignore", "ignored.py\n");
    let plain = write(root, "keep.py", "");
    let nested = write(root, "pkg/deep/keep.py", "");
    let near_miss = write(root, "builder/x.py", "");

    let discovered = run(&[plain.clone(), nested.clone(), near_miss.clone()], true);
    assert_eq!(discovered.files, sorted(vec![plain, nested, near_miss]));
    assert!(discovered.excluded.is_empty(), "{:?}", discovered.excluded);
    assert!(discovered.errors.is_empty(), "{:?}", discovered.errors);
}

#[test]
fn force_exclude_splits_named_files_between_files_and_excluded() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", NO_EXCLUDE_KEY);
    let keep = write(root, "keep.py", "");
    let skipped = write(root, "build/b.py", "");

    let discovered = run(&[skipped.clone(), keep.clone()], true);
    assert_eq!(discovered.files, vec![keep]);
    assert_eq!(discovered.excluded, vec![skipped]);
}

#[test]
fn every_named_file_excluded_leaves_files_and_errors_empty() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", "extend-exclude = [\"generated\"]\n");
    write(root, ".gitignore", "ignored.py\n");
    let paths = vec![
        write(root, "build/b.py", ""),
        write(root, "generated/g.py", ""),
        write(root, "ignored.py", ""),
        write(root, ".hidden.py", ""),
        write(root, ".venv/v.py", ""),
    ];

    let discovered = run(&paths, true);
    assert!(discovered.files.is_empty(), "{:?}", discovered.files);
    assert!(discovered.errors.is_empty(), "{:?}", discovered.errors);
    assert_eq!(sorted(discovered.excluded), sorted(paths));
}

#[test]
fn force_exclude_does_not_report_entries_skipped_by_a_walk() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", NO_EXCLUDE_KEY);
    let keep = write(root, "keep.py", "");
    write(root, "build/b.py", "");
    write(root, ".hidden/h.py", "");

    let discovered = run(&[root.to_path_buf()], true);
    assert_eq!(discovered.files, vec![keep]);
    assert!(discovered.excluded.is_empty(), "{:?}", discovered.excluded);
}

#[test]
fn named_file_and_walked_dir_together_under_force_exclude() {
    let tmp = project();
    let root = tmp.path();
    write(root, "knar.toml", NO_EXCLUDE_KEY);
    let walked = write(root, "src/a.py", "");
    write(root, "src/build/b.py", "");
    let skipped = write(root, "build/named.py", "");

    let discovered = run(&[skipped.clone(), root.join("src")], true);
    assert_eq!(discovered.files, vec![walked]);
    assert_eq!(discovered.excluded, vec![skipped]);
}

// Named directories

#[test]
fn a_named_dir_matching_extend_exclude_is_still_walked() {
    for force_exclude in [false, true] {
        let tmp = project();
        let root = tmp.path();
        write(root, "knar.toml", "extend-exclude = [\"generated\"]\n");
        let top = write(root, "generated/g.py", "");
        let deep = write(root, "generated/pkg/h.py", "");
        write(root, "generated/build/skipped.py", "");

        let discovered = run(&[root.join("generated")], force_exclude);
        assert_eq!(
            discovered.files,
            sorted(vec![top, deep]),
            "force_exclude = {force_exclude}"
        );
        assert!(discovered.excluded.is_empty(), "{:?}", discovered.excluded);
    }
}

#[test]
fn a_named_dir_matching_exclude_skips_its_excluded_subdirs() {
    for force_exclude in [false, true] {
        let tmp = project();
        let root = tmp.path();
        write(root, "knar.toml", "exclude = [\"generated\"]\n");
        let top = write(root, "generated/g.py", "");
        let kept = write(root, "generated/build/b.py", "");
        write(root, "generated/pkg/generated/inner.py", "");

        let discovered = run(&[root.join("generated")], force_exclude);
        assert_eq!(
            discovered.files,
            sorted(vec![top, kept]),
            "force_exclude = {force_exclude}"
        );
        assert!(discovered.excluded.is_empty(), "{:?}", discovered.excluded);
    }
}

#[test]
fn a_named_default_excluded_dir_is_still_walked_and_skips_its_excluded_subdirs() {
    for force_exclude in [false, true] {
        let tmp = project();
        let root = tmp.path();
        write(root, "knar.toml", NO_EXCLUDE_KEY);
        let top = write(root, "build/a.py", "");
        let deep = write(root, "build/lib/b.py", "");
        write(root, "build/dist/skipped.py", "");
        write(root, "build/lib/node_modules/skipped.py", "");

        let discovered = run(&[root.join("build")], force_exclude);
        assert_eq!(
            discovered.files,
            sorted(vec![top, deep]),
            "force_exclude = {force_exclude}"
        );
        assert!(discovered.excluded.is_empty(), "{:?}", discovered.excluded);
    }
}

#[test]
fn a_named_default_excluded_dir_without_a_config_is_still_walked() {
    let tmp = project();
    let root = tmp.path();
    let top = write(root, "build/a.py", "");
    write(root, "build/dist/skipped.py", "");

    let discovered = discover(&[root.join("build")]).expect("discovery succeeds");
    assert_eq!(discovered.files, vec![top]);
}

#[test]
fn a_named_anchored_dir_is_still_walked() {
    for force_exclude in [false, true] {
        let tmp = project();
        let root = tmp.path();
        write(root, "knar.toml", "exclude = [\"/scripts\"]\n");
        let top = write(root, "scripts/s.py", "");

        let discovered = run(&[root.join("scripts")], force_exclude);
        assert_eq!(
            discovered.files,
            vec![top],
            "force_exclude = {force_exclude}"
        );
    }
}
