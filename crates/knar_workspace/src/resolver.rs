//! Finding the configuration that governs a directory.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use knar_linter::{DEFAULT_TARGET_VERSION, PythonVersion};

use crate::ConfigError;
use crate::config::{absolute, read_requires_python, read_table, requires_python_of};
use crate::options::{self, Options};
use crate::project::ProjectConfig;

const KNAR_TOML: &str = "knar.toml";
const PYPROJECT_TOML: &str = "pyproject.toml";

/// What the command line says about the configuration.
#[derive(Debug, Clone, Default)]
pub struct CliOverrides {
    /// `--target-version`: beats the config and `requires-python`.
    pub target_version: Option<PythonVersion>,
    /// `--select`: replaces the selection of the config.
    pub select: Option<Vec<String>>,
    /// `--ignore`: ignores more rules than the config does.
    pub ignore: Vec<String>,
    /// `--extend-select`: selects more rules than the config does.
    pub extend_select: Vec<String>,
}

type Resolved = Result<Arc<ProjectConfig>, ConfigError>;

#[derive(Debug, Default)]
struct Cache {
    /// The configuration of each directory asked for or passed on the way up.
    dirs: HashMap<PathBuf, Resolved>,
    /// The configuration of a tree without any config file.
    defaults: Option<Resolved>,
}

/// Finds and reads the configuration of directories, once per directory and once per file.
///
/// Cloning is cheap: the clones share the command line overrides and the cache.
#[derive(Debug, Default, Clone)]
pub struct Resolver {
    inner: Arc<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    cli: CliOverrides,
    cache: Mutex<Cache>,
}

impl Resolver {
    pub fn new(cli: CliOverrides) -> Self {
        Self {
            inner: Arc::new(Inner {
                cli,
                cache: Mutex::default(),
            }),
        }
    }

    /// The configuration of `dir`: the one of the nearest directory (`dir` first) that holds a
    /// `knar.toml` or a `pyproject.toml`. When both are there, `knar.toml` wins and the
    /// `[tool.knar]` table is ignored; a `pyproject.toml` without `[tool.knar]` gives the defaults.
    /// Nothing is merged between configs. A relative `dir` is taken against the current directory.
    ///
    /// Directories under the same config get the same [`Arc`]. A config that fails to load fails
    /// again, with the same error, for every directory it governs.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] when the config file cannot be read, is not valid TOML or has a
    /// wrong setting, or when `requires-python` is needed and invalid.
    pub fn resolve(&self, dir: &Path) -> Result<Arc<ProjectConfig>, ConfigError> {
        self.inner.resolve(dir)
    }
}

impl Inner {
    fn resolve(&self, dir: &Path) -> Result<Arc<ProjectConfig>, ConfigError> {
        let dir = absolute(dir).map_err(|error| ConfigError::Read {
            path: dir.to_path_buf(),
            message: error.to_string(),
        })?;
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        let mut visited = Vec::new();
        let mut resolved = None;
        for candidate in dir.ancestors() {
            if let Some(cached) = cache.dirs.get(candidate) {
                resolved = Some(cached.clone());
                break;
            }
            visited.push(candidate);
            if has_config_file(candidate) {
                resolved = Some(self.load(candidate));
                break;
            }
        }
        let resolved = resolved.unwrap_or_else(|| {
            cache
                .defaults
                .get_or_insert_with(|| {
                    let target = self.cli.target_version.unwrap_or(DEFAULT_TARGET_VERSION);
                    ProjectConfig::new(None, Options::default(), target, &self.cli).map(Arc::new)
                })
                .clone()
        });
        for visited in visited {
            cache.dirs.insert(visited.to_path_buf(), resolved.clone());
        }
        resolved
    }

    /// Reads the config of `dir`, which has a `knar.toml` or a `pyproject.toml`.
    fn load(&self, dir: &Path) -> Resolved {
        let knar_toml = dir.join(KNAR_TOML);
        let pyproject = dir.join(PYPROJECT_TOML);
        let settled = |options: &Options| self.cli.target_version.or(options.target_version);
        let (file, options, target_version) = if is_file(&knar_toml) {
            let options = options::from_knar_toml(&read_table(&knar_toml)?, &knar_toml)?;
            let target_version = match settled(&options) {
                Some(version) => version,
                None if is_file(&pyproject) => {
                    read_requires_python(&pyproject, DEFAULT_TARGET_VERSION)?
                        .unwrap_or(DEFAULT_TARGET_VERSION)
                }
                None => DEFAULT_TARGET_VERSION,
            };
            (Some(knar_toml), options, target_version)
        } else {
            let table = read_table(&pyproject)?;
            let options = options::from_pyproject(&table, &pyproject)?;
            let file = options.is_some().then_some(pyproject.as_path());
            let options = options.unwrap_or_default();
            let target_version = match settled(&options) {
                Some(version) => version,
                None => requires_python_of(&pyproject, &table, DEFAULT_TARGET_VERSION)?
                    .unwrap_or(DEFAULT_TARGET_VERSION),
            };
            return ProjectConfig::new(file, options, target_version, &self.cli).map(Arc::new);
        };
        ProjectConfig::new(file.as_deref(), options, target_version, &self.cli).map(Arc::new)
    }
}

fn is_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|metadata| metadata.is_file())
}

fn has_config_file(dir: &Path) -> bool {
    is_file(&dir.join(KNAR_TOML)) || is_file(&dir.join(PYPROJECT_TOML))
}
