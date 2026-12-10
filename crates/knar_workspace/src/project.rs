//! The configuration that governs a directory: its settings and exclusions.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use knar_linter::{LinterSettings, PythonVersion, Rule, RuleOptions, RuleSet};

use crate::ConfigError;
use crate::config::absolute;
use crate::options::Options;
use crate::resolver::CliOverrides;

/// The `exclude` list used when the configuration sets none: Ruff's defaults that are not hidden.
/// Hidden entries are always skipped by discovery.
pub const DEFAULT_EXCLUDE: &[&str] = &[
    "__pypackages__",
    "_build",
    "buck-out",
    "build",
    "dist",
    "node_modules",
    "site-packages",
    "venv",
];

/// The selector that names every rule.
const ALL: &str = "ALL";

/// How a configuration excludes paths.
#[derive(Debug)]
enum Exclude {
    /// No config file: any path with a part named like a [`DEFAULT_EXCLUDE`] entry.
    DefaultNames,
    /// Gitignore patterns rooted at the directory of the config file.
    Patterns(Gitignore),
}

/// The configuration of a directory tree, with the command line overrides applied.
#[derive(Debug)]
pub struct ProjectConfig {
    path: Option<PathBuf>,
    target_version: PythonVersion,
    rules: RuleSet,
    rule_options: RuleOptions,
    exclude: Exclude,
    per_file_ignores: Vec<(Gitignore, RuleSet)>,
}

impl ProjectConfig {
    /// Builds the configuration of `options`, read from `file` (`None`: no settings file, so the
    /// defaults). `file` is absolute; its directory is the root of every pattern.
    pub(crate) fn new(
        file: Option<&Path>,
        options: Options,
        target_version: PythonVersion,
        cli: &CliOverrides,
    ) -> Result<Self, ConfigError> {
        let rules = select_rules(&options, cli);
        let rule_options = options.rule_options;
        let Some(file) = file else {
            return Ok(Self {
                path: None,
                target_version,
                rules,
                rule_options,
                exclude: Exclude::DefaultNames,
                per_file_ignores: Vec::new(),
            });
        };
        let root = file.parent().unwrap_or(file);
        let prefix = options.key_prefix;
        let exclude = match &options.exclude {
            Some(patterns) => patterns.clone(),
            None => DEFAULT_EXCLUDE
                .iter()
                .map(|&entry| entry.to_owned())
                .collect(),
        };
        let exclude = exclude.iter().map(|pattern| (pattern, "exclude")).chain(
            options
                .extend_exclude
                .iter()
                .map(|pattern| (pattern, "extend-exclude")),
        );
        let mut builder = GitignoreBuilder::new(root);
        for (pattern, key) in exclude {
            builder
                .add_line(None, pattern)
                .map_err(|error| invalid_pattern(file, prefix, &[key], &error))?;
        }
        let exclude = builder
            .build()
            .map_err(|error| invalid_pattern(file, prefix, &["exclude"], &error))?;

        let mut per_file_ignores = Vec::new();
        for (pattern, selectors) in &options.per_file_ignores {
            let key = ["per-file-ignores", pattern.as_str()];
            let mut builder = GitignoreBuilder::new(root);
            builder
                .add_line(None, pattern)
                .map_err(|error| invalid_pattern(file, prefix, &key, &error))?;
            let matcher = builder
                .build()
                .map_err(|error| invalid_pattern(file, prefix, &key, &error))?;
            let ignored = selectors
                .iter()
                .flat_map(|selector| Rule::matching(selector))
                .collect();
            per_file_ignores.push((matcher, ignored));
        }
        Ok(Self {
            path: Some(file.to_path_buf()),
            target_version,
            rules,
            rule_options,
            exclude: Exclude::Patterns(exclude),
            per_file_ignores,
        })
    }

    /// The settings file this configuration comes from; `None` when it is the defaults.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Whether `exclude` and `extend-exclude` skip `path`, a directory when `is_dir`, or one of its
    /// parent directories below the config directory does. A relative path is taken against the
    /// current directory. Without a settings file, a path is excluded when a part of it named like a
    /// [`DEFAULT_EXCLUDE`] entry lies below the current directory, or is the file name when the path
    /// is not under the current directory.
    pub fn is_excluded(&self, path: &Path, is_dir: bool) -> bool {
        match &self.exclude {
            Exclude::DefaultNames => excluded_by_default_names(path),
            Exclude::Patterns(patterns) => matches_pattern(patterns, path, is_dir),
        }
    }

    /// Whether `exclude` and `extend-exclude` skip the walk entry `path` itself. Its parent
    /// directories are not looked at: a walk does not descend into the ones that are excluded, and
    /// its root is never excluded.
    pub(crate) fn excludes_entry(&self, path: &Path, is_dir: bool) -> bool {
        match &self.exclude {
            Exclude::DefaultNames => is_default_name(path.file_name()),
            Exclude::Patterns(patterns) => matches_entry(patterns, path, is_dir),
        }
    }

    /// The settings to lint `path` with: the selected rules minus the `per-file-ignores` that match
    /// it.
    pub fn settings_for(&self, path: &Path) -> LinterSettings {
        let mut rules = self.rules;
        for (matcher, ignored) in &self.per_file_ignores {
            if matches_pattern(matcher, path, false) {
                for rule in ignored.iter() {
                    rules.remove(rule);
                }
            }
        }
        LinterSettings {
            target_version: self.target_version,
            rules,
            rule_options: self.rule_options,
        }
    }
}

fn invalid_pattern(
    file: &Path,
    prefix: &str,
    segments: &[&str],
    error: &ignore::Error,
) -> ConfigError {
    let mut key = prefix.to_owned();
    key.push_str(&segments.join("."));
    ConfigError::Invalid {
        path: file.to_path_buf(),
        key,
        message: error.to_string(),
    }
}

/// Whether `name` is a [`DEFAULT_EXCLUDE`] entry.
pub(crate) fn is_default_name(name: Option<&OsStr>) -> bool {
    name.and_then(OsStr::to_str)
        .is_some_and(|name| DEFAULT_EXCLUDE.contains(&name))
}

/// Whether a part of `path` below the current directory (the file name when `path` is not under
/// it) is named like a [`DEFAULT_EXCLUDE`] entry.
pub(crate) fn excluded_by_default_names(path: &Path) -> bool {
    let Ok(path) = absolute(path) else {
        return false;
    };
    let cwd = std::env::current_dir().ok();
    below(&path, cwd.as_deref())
        .into_iter()
        .any(|part| is_default_name(part.file_name()))
}

/// `path` and its parents that lie below `base`, nearest first. When `path` is not under `base` (or
/// there is none), only `path` itself.
pub(crate) fn below<'a>(path: &'a Path, base: Option<&Path>) -> Vec<&'a Path> {
    match base {
        Some(base) if path != base && path.starts_with(base) => path
            .ancestors()
            .take_while(|ancestor| *ancestor != base)
            .collect(),
        _ => vec![path],
    }
}

/// Whether `matcher` ignores the entry `path` itself, which lies below the matcher's root.
fn matches_entry(matcher: &Gitignore, path: &Path, is_dir: bool) -> bool {
    let Ok(path) = absolute(path) else {
        return false;
    };
    path != matcher.path()
        && path.starts_with(matcher.path())
        && matcher.matched(&path, is_dir).is_ignore()
}

/// Whether `matcher` ignores `path` or one of its parents below the matcher's root.
fn matches_pattern(matcher: &Gitignore, path: &Path, is_dir: bool) -> bool {
    let Ok(path) = absolute(path) else {
        return false;
    };
    path != matcher.path()
        && path.starts_with(matcher.path())
        && matcher
            .matched_path_or_any_parents(&path, is_dir)
            .is_ignore()
}

/// How specific a selector is: `ALL` the least, otherwise the longer the more.
fn specificity(selector: &str) -> usize {
    if selector == ALL { 0 } else { selector.len() }
}

/// The rules the config and the command line select, following Ruff's rule table: per layer
/// (config, then command line) the selectors apply by ascending specificity, a select before an
/// ignore of the same specificity. A layer with `select` starts from nothing; one without edits the
/// result of the layers before it. A layer that selects nothing but ignores some rules hands those
/// ignores to the next layer.
fn select_rules(options: &Options, cli: &CliOverrides) -> RuleSet {
    struct Layer<'a> {
        select: Option<&'a [String]>,
        ignore: &'a [String],
        extend_select: &'a [String],
    }
    let default_select = [ALL.to_owned()];
    let layers = [
        Layer {
            select: Some(options.select.as_deref().unwrap_or(&default_select)),
            ignore: &options.ignore,
            extend_select: &[],
        },
        Layer {
            select: cli.select.as_deref(),
            ignore: &cli.ignore,
            extend_select: &cli.extend_select,
        },
    ];

    let mut rules = RuleSet::empty();
    let mut carried_ignores: &[String] = &[];
    for layer in layers {
        if layer.select.is_some_and(<[String]>::is_empty)
            && layer.extend_select.is_empty()
            && !layer.ignore.is_empty()
        {
            carried_ignores = layer.ignore;
            continue;
        }
        let selects = layer
            .select
            .into_iter()
            .flatten()
            .chain(layer.extend_select)
            .map(|selector| (selector.as_str(), true));
        let ignores = std::mem::take(&mut carried_ignores)
            .iter()
            .chain(layer.ignore)
            .map(|selector| (selector.as_str(), false));
        let mut updates: Vec<_> = selects.chain(ignores).collect();
        updates.sort_by_key(|&(selector, _)| specificity(selector));
        if layer.select.is_some() {
            rules = RuleSet::empty();
        }
        for (selector, enable) in updates {
            for rule in Rule::matching(selector) {
                if enable {
                    rules.insert(rule);
                } else {
                    rules.remove(rule);
                }
            }
        }
    }
    rules
}
