//! Configuration loading (`[tool.knar]` in `pyproject.toml`, or `knar.toml`) and file discovery.

use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use ignore::{Match, WalkBuilder};

mod config;
mod options;
mod project;
mod resolver;

pub use config::{ConfigError, InvalidRequiresPython, parse_requires_python, requires_python};
pub use project::{DEFAULT_EXCLUDE, ProjectConfig};
pub use resolver::{CliOverrides, Resolver};

/// Why file discovery failed.
#[derive(Debug, thiserror::Error)]
pub enum DiscoveryError {
    /// A path given on the command line does not exist.
    #[error("{}: No such file or directory", path.display())]
    NotFound { path: PathBuf },
    /// Walking a directory failed.
    #[error("{}: {message}", path.display())]
    Walk { path: PathBuf, message: String },
    /// A path given on the command line is neither a directory nor a regular file.
    #[error("{}: Not a regular file", path.display())]
    NotAFile { path: PathBuf },
}

impl DiscoveryError {
    /// The path the error is about.
    fn path(&self) -> &Path {
        match self {
            Self::NotFound { path } | Self::Walk { path, .. } | Self::NotAFile { path } => path,
        }
    }
}

/// What discovery found: the files to lint and the problems met on the way.
#[derive(Debug, Default)]
pub struct Discovered {
    /// The Python files found, sorted and without duplicates.
    pub files: Vec<PathBuf>,
    /// Files named on the command line that `--force-exclude` skipped, sorted and without
    /// duplicates, in the form they were given.
    pub excluded: Vec<PathBuf>,
    /// Problems that did not stop discovery, sorted by path.
    pub errors: Vec<DiscoveryError>,
}

/// Finds the Python files under `paths` with the default configuration and no force-exclude; see
/// [`discover_with`].
///
/// # Errors
///
/// Returns [`DiscoveryError::NotFound`] for the first path (in argument order) that does not exist.
pub fn discover(paths: &[PathBuf]) -> Result<Discovered, DiscoveryError> {
    discover_with(paths, &Resolver::default(), false)
}

/// Finds the Python files (`*.py`, `*.pyi`) under `paths`; empty `paths` means `["."]`.
///
/// A file given explicitly is always included, unless `force_exclude` is set and it is excluded by
/// the `exclude` / `extend-exclude` of its configuration, or it, or a directory above it, is one a
/// walk would skip: hidden, matched by a `.gitignore` or `.ignore` file, by the `.git/info/exclude`
/// of a repository (also a linked worktree's), or by the global gitignore, also outside a git
/// repository, or excluded by the configuration governing its parent. The directories above it
/// count up to the current directory when the file is under it, else up to its git root, else up to
/// the filesystem root. Such files are listed in [`Discovered::excluded`].
///
/// A directory is walked honouring `.gitignore` and `.ignore` files (also outside a git
/// repository), skipping hidden entries below it and the entries that `exclude` / `extend-exclude`
/// of the configuration governing their directory skip. The directory itself is never excluded,
/// whether `force_exclude` is set or not. A configuration that fails to load counts as the default
/// one here: the caller reports the error when it asks the resolver for the settings. Symlinked
/// directories are not descended into. The files are sorted and free of duplicates; paths keep the
/// form they were given in, except that a leading `./` is removed.
///
/// # Errors
///
/// Returns [`DiscoveryError::NotFound`] for the first path (in argument order) that does not
/// exist. Every other problem is collected in [`Discovered::errors`] and the rest is still found.
pub fn discover_with(
    paths: &[PathBuf],
    resolver: &Resolver,
    force_exclude: bool,
) -> Result<Discovered, DiscoveryError> {
    let default = [PathBuf::from(".")];
    let paths = if paths.is_empty() { &default } else { paths };

    for path in paths {
        if let Err(error) = fs::symlink_metadata(path)
            && error.kind() == io::ErrorKind::NotFound
        {
            return Err(DiscoveryError::NotFound { path: path.clone() });
        }
    }

    let mut files = BTreeSet::new();
    let mut excluded = BTreeSet::new();
    let mut errors = Vec::new();
    let mut ignore_files = IgnoreFiles::default();
    for path in paths {
        match fs::metadata(path) {
            Ok(metadata) if metadata.is_dir() => walk(path, resolver, &mut files, &mut errors),
            Ok(metadata) if metadata.is_file() => {
                if force_exclude && is_force_excluded(path, resolver, &mut ignore_files) {
                    excluded.insert(strip_current_dir(path));
                } else {
                    files.insert(strip_current_dir(path));
                }
            }
            Ok(_) => errors.push(DiscoveryError::NotAFile {
                path: strip_current_dir(path),
            }),
            Err(error) => errors.push(DiscoveryError::Walk {
                path: strip_current_dir(path),
                message: io_message(&error),
            }),
        }
    }

    errors.sort_by(|a, b| {
        a.path()
            .cmp(b.path())
            .then_with(|| a.to_string().cmp(&b.to_string()))
    });
    errors.dedup_by(|a, b| a.path() == b.path() && a.to_string() == b.to_string());
    Ok(Discovered {
        files: files.into_iter().collect(),
        excluded: excluded.into_iter().collect(),
        errors,
    })
}

/// Adds the Python files below the directory `root` to `files` and the problems to `errors`.
fn walk(
    root: &Path,
    resolver: &Resolver,
    files: &mut BTreeSet<PathBuf>,
    errors: &mut Vec<DiscoveryError>,
) {
    let root = strip_current_dir(root);
    let resolver = resolver.clone();
    let walker = WalkBuilder::new(&root)
        .require_git(false)
        .filter_entry(move |entry| entry.depth() == 0 || !is_walk_excluded(&resolver, entry))
        .build();
    for entry in walker {
        match entry {
            Ok(entry) => {
                if is_python(entry.path()) && is_python_file(&entry) {
                    files.insert(strip_current_dir(entry.path()));
                }
            }
            Err(error) => collect_errors(&error, &root, errors),
        }
    }
}

/// Whether the configuration governing the directory of the walk entry excludes the entry.
fn is_walk_excluded(resolver: &Resolver, entry: &ignore::DirEntry) -> bool {
    let path = entry.path();
    let is_dir = entry.file_type().is_some_and(|kind| kind.is_dir());
    match path.parent().map(|dir| resolver.resolve(dir)) {
        Some(Ok(config)) => config.excludes_entry(path, is_dir),
        _ => project::is_default_name(path.file_name()),
    }
}

/// Whether `--force-exclude` skips the file `path` given on the command line: its own
/// configuration excludes it, or it, or a directory above it, is one a walk would skip.
///
/// The directories looked at are those below the current directory when the file is under it,
/// otherwise those below the git root of the file, otherwise all of them. Each is skipped when it
/// is hidden, when the ignore files ignore it, or when the configuration governing its parent
/// directory excludes it. Where no configuration file governs, the default names count only below
/// the current directory, as in a walk started there.
fn is_force_excluded(path: &Path, resolver: &Resolver, ignore_files: &mut IgnoreFiles) -> bool {
    let Ok(path) = config::absolute(path) else {
        return false;
    };
    let own_config = path.parent().and_then(|dir| resolver.resolve(dir).ok());
    let excluded = match &own_config {
        Some(config) => config.is_excluded(&path, false),
        None => project::excluded_by_default_names(&path),
    };
    if excluded {
        return true;
    }
    let cwd = std::env::current_dir()
        .ok()
        .filter(|cwd| path.starts_with(cwd));
    let under_cwd = cwd.is_some();
    let base = match cwd {
        Some(cwd) => Some(cwd),
        None => path
            .ancestors()
            .skip(1)
            .find(|dir| dir.join(".git").exists())
            .or_else(|| path.ancestors().last())
            .map(Path::to_path_buf),
    };
    project::below(&path, base.as_deref())
        .into_iter()
        .any(|part| {
            let is_dir = part != path;
            let hidden = part
                .file_name()
                .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."));
            let configured = part
                .parent()
                .and_then(|dir| resolver.resolve(dir).ok())
                .is_some_and(|config| {
                    (under_cwd || config.path().is_some()) && config.excludes_entry(part, is_dir)
                });
            hidden || configured || ignore_files.ignores(part, is_dir)
        })
}

/// The ignore files of directories, read once, and the global gitignore.
#[derive(Default)]
struct IgnoreFiles {
    dirs: HashMap<PathBuf, [Gitignore; 3]>,
    global: OnceCell<Gitignore>,
}

impl IgnoreFiles {
    /// Whether the ignore files above `path` ignore it, the way a walk applies them: `.ignore`
    /// files first, then `.gitignore` files, then the `.git/info/exclude` of a repository, then the
    /// global gitignore; within a kind the nearest directory first.
    fn ignores(&mut self, path: &Path, is_dir: bool) -> bool {
        for dir in path.ancestors().skip(1) {
            self.dirs
                .entry(dir.to_path_buf())
                .or_insert_with(|| directory_matchers(dir));
        }
        for kind in 0..3 {
            for dir in path.ancestors().skip(1) {
                if let Some(matchers) = self.dirs.get(dir) {
                    match matchers[kind].matched(path, is_dir) {
                        Match::Ignore(_) => return true,
                        Match::Whitelist(_) => return false,
                        Match::None => {}
                    }
                }
            }
        }
        let global = self.global.get_or_init(|| Gitignore::global().0);
        matches!(global.matched(path, is_dir), Match::Ignore(_))
    }
}

/// The matchers of `.ignore`, `.gitignore` and `.git/info/exclude` in `dir`, each rooted at `dir`.
fn directory_matchers(dir: &Path) -> [Gitignore; 3] {
    let mut exclude = GitignoreBuilder::new(dir);
    if let Some(file) = git_exclude_file(dir) {
        // A missing or unreadable exclude file leaves the matcher empty.
        let _ = exclude.add(file);
    }
    [
        Gitignore::new(dir.join(".ignore")).0,
        Gitignore::new(dir.join(".gitignore")).0,
        exclude.build().unwrap_or_else(|_| Gitignore::empty()),
    ]
}

/// The `info/exclude` file of the git repository whose working tree is `dir`, if `dir` is one.
///
/// `.git` is a directory, or in a linked worktree a file `gitdir: <path>` (absolute, or relative
/// to `dir`). That git directory may hold a `commondir` file naming the directory shared by all
/// worktrees (absolute, or relative to the git directory), which then holds `info/exclude`.
fn git_exclude_file(dir: &Path) -> Option<PathBuf> {
    let dot_git = dir.join(".git");
    let git_dir = if dot_git.is_dir() {
        dot_git
    } else {
        let content = fs::read_to_string(&dot_git).ok()?;
        let target = content.lines().next()?.strip_prefix("gitdir:")?.trim();
        dir.join(target)
    };
    let common_dir = fs::read_to_string(git_dir.join("commondir"))
        .ok()
        .and_then(|content| content.lines().next().map(|line| git_dir.join(line.trim())))
        .unwrap_or(git_dir);
    Some(common_dir.join("info/exclude"))
}

/// Whether the walk entry is a regular file, or a symlink to one.
fn is_python_file(entry: &ignore::DirEntry) -> bool {
    match entry.file_type() {
        Some(kind) if kind.is_file() => true,
        Some(kind) if kind.is_symlink() => {
            fs::metadata(entry.path()).is_ok_and(|metadata| metadata.is_file())
        }
        _ => false,
    }
}

/// Turns a walk error into `Walk` errors, one per underlying problem, each with the path it is
/// about (`root` when the error names none) and a message that does not repeat that path.
fn collect_errors(error: &ignore::Error, root: &Path, errors: &mut Vec<DiscoveryError>) {
    match error {
        ignore::Error::Partial(inner) => {
            for error in inner {
                collect_errors(error, root, errors);
            }
        }
        ignore::Error::WithDepth { err, .. } => collect_errors(err, root, errors),
        ignore::Error::WithPath { path, err } => {
            let mut inner = Vec::new();
            collect_errors(err, path, &mut inner);
            errors.extend(inner.into_iter().map(|error| match error {
                DiscoveryError::Walk { path: _, message } => DiscoveryError::Walk {
                    path: strip_current_dir(path),
                    message,
                },
                other => other,
            }));
        }
        ignore::Error::Io(error) => errors.push(DiscoveryError::Walk {
            path: strip_current_dir(root),
            message: io_message(error),
        }),
        other => errors.push(DiscoveryError::Walk {
            path: strip_current_dir(root),
            message: other.to_string(),
        }),
    }
}

/// The text of an I/O error without the path that walking libraries wrap around it.
fn io_message(error: &io::Error) -> String {
    match error.raw_os_error() {
        Some(code) => io::Error::from_raw_os_error(code).to_string(),
        None => io::Error::from(error.kind()).to_string(),
    }
}

/// Removes a leading `./` from `path`; `.` itself stays `.`.
fn strip_current_dir(path: &Path) -> PathBuf {
    match path.strip_prefix(".") {
        Ok(rest) if !rest.as_os_str().is_empty() => rest.to_path_buf(),
        _ => path.to_path_buf(),
    }
}

/// Whether `path` has the extension `py` or `pyi`.
fn is_python(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension == "py" || extension == "pyi")
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use tempfile::TempDir;

    use super::{DiscoveryError, discover};

    /// A temporary project root. The default `tempdir()` name starts with a dot, which would
    /// look hidden, so the prefix is set.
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

    fn found(paths: &[PathBuf]) -> Vec<PathBuf> {
        discover(paths).expect("discovery succeeds").files
    }

    /// Creates a named pipe; `false` when `mkfifo` is not available.
    fn make_fifo(path: &Path) -> bool {
        Command::new("mkfifo")
            .arg(path)
            .status()
            .is_ok_and(|status| status.success())
    }

    #[test]
    fn finds_py_and_pyi_files_recursively() {
        let tmp = project();
        let root = tmp.path();
        let a = write(root, "a.py", "");
        let b = write(root, "pkg/b.py", "");
        let c = write(root, "pkg/sub/c.pyi", "");

        let mut expected = vec![a, b, c];
        expected.sort();
        assert_eq!(found(&[root.to_path_buf()]), expected);
    }

    #[test]
    fn ignores_other_extensions_and_extensionless_files() {
        let tmp = project();
        let root = tmp.path();
        let keep = write(root, "keep.py", "");
        write(root, "notes.txt", "");
        write(root, "cached.pyc", "");
        write(root, "Makefile", "");
        write(root, "pkg/data.json", "");
        write(root, "pkg/py", "");

        assert_eq!(found(&[root.to_path_buf()]), vec![keep]);
    }

    #[test]
    fn result_is_sorted() {
        let tmp = project();
        let root = tmp.path();
        write(root, "z.py", "");
        write(root, "m/b.py", "");
        write(root, "m/a.py", "");
        write(root, "a.pyi", "");
        write(root, "b/c.py", "");

        let result = found(&[root.to_path_buf()]);
        assert_eq!(result.len(), 5);
        let mut sorted = result.clone();
        sorted.sort();
        assert_eq!(result, sorted);
    }

    #[test]
    fn same_directory_given_twice_is_deduplicated() {
        let tmp = project();
        let root = tmp.path();
        let a = write(root, "a.py", "");
        let b = write(root, "pkg/b.py", "");

        let result = found(&[root.to_path_buf(), root.to_path_buf()]);
        let mut expected = vec![a, b];
        expected.sort();
        assert_eq!(result, expected);
    }

    #[test]
    fn a_file_and_its_directory_are_deduplicated() {
        let tmp = project();
        let root = tmp.path();
        let a = write(root, "a.py", "");
        let b = write(root, "b.py", "");

        let result = found(&[a.clone(), root.to_path_buf()]);
        assert_eq!(result, vec![a, b]);
    }

    #[test]
    fn honours_gitignore_outside_a_git_repository() {
        let tmp = project();
        let root = tmp.path();
        write(root, ".gitignore", "ignored.py\nbuild/\n");
        let keep = write(root, "keep.py", "");
        write(root, "ignored.py", "");
        write(root, "build/gen.py", "");

        assert_eq!(found(&[root.to_path_buf()]), vec![keep]);
    }

    #[test]
    fn honours_nested_gitignore() {
        let tmp = project();
        let root = tmp.path();
        let top = write(root, "top.py", "");
        let kept = write(root, "pkg/kept.py", "");
        write(root, "pkg/.gitignore", "skipped.py\n");
        write(root, "pkg/skipped.py", "");
        let sibling = write(root, "other/skipped.py", "");

        let mut expected = vec![top, kept, sibling];
        expected.sort();
        assert_eq!(found(&[root.to_path_buf()]), expected);
    }

    #[test]
    fn honours_ignore_file() {
        let tmp = project();
        let root = tmp.path();
        write(root, ".ignore", "generated/\nskip_me.py\n");
        let keep = write(root, "keep.py", "");
        write(root, "skip_me.py", "");
        write(root, "generated/g.py", "");

        assert_eq!(found(&[root.to_path_buf()]), vec![keep]);
    }

    #[test]
    fn skips_hidden_directories() {
        let tmp = project();
        let root = tmp.path();
        let keep = write(root, "keep.py", "");
        write(root, ".venv/lib/site.py", "");
        write(root, ".hidden/x.py", "");
        write(root, "pkg/.cache/y.py", "");

        assert_eq!(found(&[root.to_path_buf()]), vec![keep]);
    }

    #[test]
    fn skips_hidden_files() {
        let tmp = project();
        let root = tmp.path();
        let keep = write(root, "keep.py", "");
        write(root, ".secret.py", "");
        write(root, "pkg/.stub.pyi", "");

        assert_eq!(found(&[root.to_path_buf()]), vec![keep]);
    }

    #[test]
    fn explicit_file_is_included_although_gitignore_excludes_it() {
        let tmp = project();
        let root = tmp.path();
        write(root, ".gitignore", "ignored.py\n");
        let ignored = write(root, "ignored.py", "");

        assert_eq!(found(std::slice::from_ref(&ignored)), vec![ignored]);
    }

    #[test]
    fn explicit_file_is_included_although_ignore_file_excludes_it() {
        let tmp = project();
        let root = tmp.path();
        write(root, ".ignore", "ignored.py\n");
        let ignored = write(root, "ignored.py", "");

        assert_eq!(found(std::slice::from_ref(&ignored)), vec![ignored]);
    }

    #[test]
    fn explicit_hidden_file_is_included() {
        let tmp = project();
        let root = tmp.path();
        let hidden = write(root, ".secret.py", "");

        assert_eq!(found(std::slice::from_ref(&hidden)), vec![hidden]);
    }

    #[test]
    fn explicit_file_in_hidden_directory_is_included() {
        let tmp = project();
        let root = tmp.path();
        let file = write(root, ".venv/x.py", "");

        assert_eq!(found(std::slice::from_ref(&file)), vec![file]);
    }

    #[test]
    fn explicit_file_with_a_non_python_extension_is_included() {
        let tmp = project();
        let root = tmp.path();
        let notes = write(root, "notes.txt", "");
        let script = write(root, "script", "");

        let mut expected = vec![notes.clone(), script.clone()];
        expected.sort();
        assert_eq!(found(&[notes, script]), expected);
    }

    #[test]
    fn explicit_file_next_to_a_directory_walk() {
        let tmp = project();
        let root = tmp.path();
        write(root, ".gitignore", "ignored.py\n");
        let walked = write(root, "src/a.py", "");
        let ignored = write(root, "ignored.py", "");

        let mut expected = vec![walked, ignored.clone()];
        expected.sort();
        assert_eq!(found(&[root.join("src"), ignored]), expected);
    }

    #[test]
    fn missing_path_is_not_found() {
        let tmp = project();
        let missing = tmp.path().join("missing.py");

        let error = discover(std::slice::from_ref(&missing)).expect_err("a missing path fails");
        match &error {
            DiscoveryError::NotFound { path } => assert_eq!(path, &missing),
            other => panic!("expected NotFound, got {other:?}"),
        }
        assert_eq!(
            error.to_string(),
            format!("{}: No such file or directory", missing.display())
        );
    }

    #[test]
    fn first_missing_path_in_argument_order_is_reported() {
        let tmp = project();
        let root = tmp.path();
        let existing = write(root, "a.py", "");
        let first = root.join("zzz_missing_first");
        let second = root.join("aaa_missing_second");

        let error = discover(&[existing, first.clone(), second]).expect_err("missing paths fail");
        match error {
            DiscoveryError::NotFound { path } => assert_eq!(path, first),
            other => panic!("expected NotFound, got {other:?}"),
        }
    }

    #[test]
    fn missing_path_fails_even_when_other_paths_are_fine() {
        let tmp = project();
        let root = tmp.path();
        write(root, "a.py", "");
        let missing = root.join("gone");

        let result = discover(&[root.to_path_buf(), missing.clone()]);
        match result {
            Err(DiscoveryError::NotFound { path }) => assert_eq!(path, missing),
            other => panic!("expected NotFound, got {other:?}"),
        }
    }

    #[test]
    fn directory_without_python_files_gives_an_empty_list() {
        let tmp = project();
        let root = tmp.path();
        write(root, "readme.txt", "");
        write(root, "pkg/data.json", "");

        assert_eq!(found(&[root.to_path_buf()]), Vec::<PathBuf>::new());
    }

    #[test]
    fn empty_directory_gives_an_empty_list() {
        let tmp = project();

        assert_eq!(found(&[tmp.path().to_path_buf()]), Vec::<PathBuf>::new());
    }

    #[test]
    fn paths_keep_the_form_they_were_given() {
        let tmp = project();
        let root = tmp.path();
        let a = write(root, "src/a.py", "");
        let nested = write(root, "src/pkg/b.py", "");

        let given = root.join("src");
        let result = found(std::slice::from_ref(&given));
        assert_eq!(result, vec![a, nested]);
        assert!(result.iter().all(|path| path.starts_with(&given)));
    }

    #[test]
    fn paths_are_not_canonicalized() {
        let tmp = project();
        let root = tmp.path();
        write(root, "src/a.py", "");

        // A path with a `..` component stays as written.
        let given = root.join("src").join("..").join("src");
        let result = found(std::slice::from_ref(&given));
        assert_eq!(result, vec![given.join("a.py")]);
    }

    // A leading `./` is stripped before dedup, but a test needs a relative path, which means
    // changing the process working directory. The CLI tests cover it.

    #[cfg(unix)]
    #[test]
    fn unreadable_subdirectory_is_a_walk_error_and_the_rest_is_found() {
        use std::fs::Permissions;
        use std::os::unix::fs::PermissionsExt;

        let tmp = project();
        let root = tmp.path();
        let a = write(root, "a.py", "");
        let b = write(root, "zeta/b.py", "");
        let locked = root.join("locked");
        write(root, "locked/hidden_from_us.py", "");
        fs::set_permissions(&locked, Permissions::from_mode(0o000)).expect("chmod the directory");
        if fs::read_dir(&locked).is_ok() {
            // Running as a user that ignores permissions (root): nothing to test.
            fs::set_permissions(&locked, Permissions::from_mode(0o755)).expect("restore");
            return;
        }

        let result = discover(&[root.to_path_buf()]);
        fs::set_permissions(&locked, Permissions::from_mode(0o755)).expect("restore");

        let discovered = result.expect("an unreadable subdirectory is not fatal");
        let mut expected = vec![a, b];
        expected.sort();
        assert_eq!(discovered.files, expected);
        assert_eq!(discovered.errors.len(), 1, "{:?}", discovered.errors);
        let error = &discovered.errors[0];
        assert!(matches!(error, DiscoveryError::Walk { .. }), "{error:?}");
        let text = error.to_string();
        let root_text = root.display().to_string();
        assert_eq!(
            text.matches(&root_text).count(),
            1,
            "the path must appear once in {text:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlink_to_a_python_file_is_included_in_a_walk() {
        use std::os::unix::fs::symlink;

        let tmp = project();
        let root = tmp.path();
        let target = write(root, "real/target.py", "");
        write(root, "src/.keep", "");
        let link = root.join("src/link.py");
        symlink(&target, &link).expect("create a symlink");

        assert_eq!(found(&[root.join("src")]), vec![link]);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_is_judged_by_its_own_name() {
        use std::os::unix::fs::symlink;

        let tmp = project();
        let root = tmp.path();
        let target = write(root, "real/target.py", "");
        write(root, "src/.keep", "");
        symlink(&target, root.join("src/alias.txt")).expect("create a symlink");

        assert_eq!(found(&[root.join("src")]), Vec::<PathBuf>::new());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_directory_is_not_descended_into() {
        use std::os::unix::fs::symlink;

        let tmp = project();
        let root = tmp.path();
        write(root, "real/a.py", "");
        let kept = write(root, "src/b.py", "");
        symlink(root.join("real"), root.join("src/linked")).expect("create a symlink");

        assert_eq!(found(&[root.join("src")]), vec![kept]);
    }

    #[cfg(unix)]
    #[test]
    fn named_pipe_given_explicitly_is_not_a_file() {
        let tmp = project();
        let root = tmp.path();
        let pipe = root.join("pipe");
        if !make_fifo(&pipe) {
            return;
        }

        let discovered = discover(std::slice::from_ref(&pipe)).expect("not fatal");
        assert!(discovered.files.is_empty(), "{:?}", discovered.files);
        assert_eq!(discovered.errors.len(), 1, "{:?}", discovered.errors);
        match &discovered.errors[0] {
            DiscoveryError::NotAFile { path } => assert_eq!(path, &pipe),
            other => panic!("expected NotAFile, got {other:?}"),
        }
        assert_eq!(
            discovered.errors[0].to_string(),
            format!("{}: Not a regular file", pipe.display())
        );
    }

    #[cfg(unix)]
    #[test]
    fn named_pipe_does_not_stop_the_other_paths() {
        let tmp = project();
        let root = tmp.path();
        let a = write(root, "a.py", "");
        let pipe = root.join("pipe");
        if !make_fifo(&pipe) {
            return;
        }

        let discovered = discover(&[pipe, a.clone()]).expect("not fatal");
        assert_eq!(discovered.files, vec![a]);
        assert_eq!(discovered.errors.len(), 1, "{:?}", discovered.errors);
    }

    #[cfg(unix)]
    #[test]
    fn dangling_symlink_given_explicitly_is_not_not_found() {
        use std::os::unix::fs::symlink;

        let tmp = project();
        let root = tmp.path();
        let dangling = root.join("dangling.py");
        symlink(root.join("nowhere.py"), &dangling).expect("create a symlink");

        let result = discover(std::slice::from_ref(&dangling));
        assert!(
            !matches!(result, Err(DiscoveryError::NotFound { .. })),
            "a dangling symlink exists: {result:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn errors_are_sorted_by_path() {
        let tmp = project();
        let root = tmp.path();
        let first = root.join("a_pipe");
        let second = root.join("m_pipe");
        let third = root.join("z_pipe");
        if !(make_fifo(&first) && make_fifo(&second) && make_fifo(&third)) {
            return;
        }

        let discovered =
            discover(&[third.clone(), first.clone(), second.clone()]).expect("not fatal");
        let paths: Vec<&PathBuf> = discovered
            .errors
            .iter()
            .map(|error| match error {
                DiscoveryError::NotAFile { path } | DiscoveryError::Walk { path, .. } => path,
                DiscoveryError::NotFound { path } => panic!("unexpected NotFound {path:?}"),
            })
            .collect();
        assert_eq!(paths, vec![&first, &second, &third]);
    }
}
