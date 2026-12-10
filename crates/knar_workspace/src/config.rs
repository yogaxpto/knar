//! Reading `requires-python` from the nearest `pyproject.toml`, and the errors of reading config.

use std::fs;
use std::path::{Component, Path, PathBuf};

use knar_python::ast::PythonVersion;

/// A `requires-python` value that is not a valid PEP 440 specifier set; holds the whole value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid requires-python specifier `{0}`")]
pub struct InvalidRequiresPython(pub String);

/// Why the configuration could not be read.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ConfigError {
    /// A configuration file was found but could not be read.
    #[error("{}: Failed to read: {message}", path.display())]
    Read { path: PathBuf, message: String },
    /// A configuration file is not valid TOML.
    #[error("{}: Invalid TOML: {message}", path.display())]
    Toml { path: PathBuf, message: String },
    /// A setting of `knar.toml` or `[tool.knar]` is wrong. `key` is the dotted key path, with the
    /// `tool.knar.` prefix in a `pyproject.toml`.
    #[error("{}: `{key}`: {message}", path.display())]
    Invalid {
        path: PathBuf,
        key: String,
        message: String,
    },
    /// `[project].requires-python` is not a valid specifier set. `value` is the raw string, or the
    /// TOML type name when the value is not a string.
    #[error("{}: Invalid `requires-python`: {value}", path.display())]
    RequiresPython { path: PathBuf, value: String },
}

/// One clause of a specifier set, reduced to what decides which minor versions it allows.
#[derive(Debug, Clone, Copy)]
enum Clause {
    /// A lower bound: `>=`, `>`, `~=`, `==` or `===`.
    Lower(PythonVersion),
    /// `<` or `<=`: allows the minors below `limit`, and `limit` itself when some release of it
    /// satisfies the clause (`at_limit`: `<=`, or `<` with a version that has a non-zero part after
    /// the minor, as in `<3.10.1`).
    Upper {
        limit: PythonVersion,
        at_limit: bool,
    },
    /// `!=3.10.*`: every release of that minor is excluded.
    NotMinor(PythonVersion),
    /// `!=3.*`: every release of that major is excluded.
    NotMajor(u8),
    /// `!=` of one release (`!=3.10`, `!=3.10.1.*`): no minor is excluded as a whole.
    Unrestricted,
}

impl Clause {
    /// The lower bound this clause gives, if it is one.
    fn lower_bound(self) -> Option<PythonVersion> {
        match self {
            Self::Lower(version) => Some(version),
            _ => None,
        }
    }

    /// Whether some release of the minor `at` satisfies this clause.
    fn allows(self, at: PythonVersion) -> bool {
        match self {
            Self::Lower(version) => at >= version,
            Self::Upper { limit, at_limit } => at < limit || (at == limit && at_limit),
            Self::NotMinor(version) => at != version,
            Self::NotMajor(major) => at.major != major,
            Self::Unrestricted => true,
        }
    }
}

/// A version as written in a clause.
struct ParsedVersion {
    /// Major.minor; a missing minor is 0.
    version: PythonVersion,
    /// How many dot-separated components were written.
    components: usize,
    /// Whether a component after the minor is non-zero.
    has_release_part: bool,
}

/// The lower bound, as major.minor, of a PEP 440 specifier set such as `>=3.8, <4`.
///
/// The result is the highest lower bound of all clauses. A version with only a major (`>=3`)
/// means `3.0`. `>` gives the same bound as `>=`.
///
/// When no clause gives a lower bound (`<4`, `<3.10`, an empty value), the specifier is judged
/// against `default`, the target version knar uses without a configured one. It gives `None` when
/// the specifier allows `default` or a later version. Otherwise it gives the highest minor of
/// `default.major` below `default` that the specifier allows, or `<major>.0` when it allows none.
/// A minor is allowed when some release of it satisfies every clause: `<3.10.1` allows 3.10,
/// `<3.10` and `<3.10.0` do not, `!=3.10.*` excludes 3.10 and `!=3.10` does not.
///
/// # Errors
///
/// Returns [`InvalidRequiresPython`] holding the whole value when a clause has an unknown or
/// missing operator, a malformed version, a version component above 255, or is empty.
pub fn parse_requires_python(
    value: &str,
    default: PythonVersion,
) -> Result<Option<PythonVersion>, InvalidRequiresPython> {
    if value.trim().is_empty() {
        return Ok(None);
    }
    let invalid = || InvalidRequiresPython(value.to_string());
    let clauses = value
        .split(',')
        .map(|clause| parse_clause(clause.trim()))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(invalid)?;
    if let Some(bound) = clauses
        .iter()
        .filter_map(|clause| clause.lower_bound())
        .max()
    {
        return Ok(Some(bound));
    }
    let allows = |major: u8, minor: u8| {
        let at = PythonVersion { major, minor };
        clauses.iter().all(|clause| clause.allows(at))
    };
    let allows_default_or_later = (default.minor..=u8::MAX)
        .any(|minor| allows(default.major, minor))
        || default
            .major
            .checked_add(1)
            .is_some_and(|next| allows(next, 0));
    if allows_default_or_later {
        return Ok(None);
    }
    let minor = (0..default.minor)
        .rev()
        .find(|&minor| allows(default.major, minor))
        .unwrap_or(0);
    Ok(Some(PythonVersion {
        major: default.major,
        minor,
    }))
}

/// One clause: `None` when invalid.
fn parse_clause(clause: &str) -> Option<Clause> {
    const OPERATORS: [&str; 8] = ["===", "==", "~=", ">=", "<=", "!=", ">", "<"];
    let operator = OPERATORS
        .into_iter()
        .find(|operator| clause.starts_with(operator))?;
    let mut version = clause[operator.len()..].trim_start();
    let mut wildcard = false;
    if matches!(operator, "==" | "!=")
        && let Some(stripped) = version.strip_suffix(".*")
    {
        version = stripped;
        wildcard = true;
    }
    let parsed = parse_version(version)?;
    let version = parsed.version;
    Some(match operator {
        "<" => Clause::Upper {
            limit: version,
            at_limit: parsed.has_release_part,
        },
        "<=" => Clause::Upper {
            limit: version,
            at_limit: true,
        },
        "!=" if wildcard && parsed.components == 1 => Clause::NotMajor(version.major),
        "!=" if wildcard && parsed.components == 2 => Clause::NotMinor(version),
        "!=" => Clause::Unrestricted,
        _ => Clause::Lower(version),
    })
}

/// `\d+(\.\d+)*` as major.minor, each component fitting `u8`; a missing minor is 0.
fn parse_version(version: &str) -> Option<ParsedVersion> {
    let mut parsed = version.split('.').map(|component| {
        if component.is_empty() || !component.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        component.parse::<u8>().ok()
    });
    let major = parsed.next()??;
    let mut components = 1;
    let minor = match parsed.next() {
        Some(minor) => {
            components += 1;
            minor?
        }
        None => 0,
    };
    let mut has_release_part = false;
    for rest in parsed {
        components += 1;
        has_release_part |= rest? != 0;
    }
    Some(ParsedVersion {
        version: PythonVersion { major, minor },
        components,
        has_release_part,
    })
}

/// The lower bound of `[project].requires-python` in the nearest `pyproject.toml`.
///
/// Walks up from `dir` (made absolute against the current directory, without resolving symlinks;
/// an empty `dir` means the current directory), `dir` itself first, and stops at the first regular
/// file named `pyproject.toml`. That file wins even when it has no `requires-python`.
///
/// Returns `Ok(None)` when no `pyproject.toml` exists up the tree, the nearest one has no
/// `[project].requires-python`, or the specifier has no lower bound and allows `default` or a later
/// version. A specifier with no lower bound that allows nothing from `default` up gives the highest
/// version it allows below `default` (see [`parse_requires_python`]).
///
/// # Errors
///
/// Returns [`ConfigError`] when the nearest `pyproject.toml` cannot be read, is not valid TOML, or
/// its `requires-python` is not a valid specifier set.
pub fn requires_python(
    dir: &Path,
    default: PythonVersion,
) -> Result<Option<PythonVersion>, ConfigError> {
    let dir = absolute(dir).map_err(|error| ConfigError::Read {
        path: dir.to_path_buf(),
        message: error.to_string(),
    })?;
    for candidate in dir.ancestors() {
        let path = candidate.join("pyproject.toml");
        if fs::metadata(&path).is_ok_and(|metadata| metadata.is_file()) {
            return read_requires_python(&path, default);
        }
    }
    Ok(None)
}

/// `dir` joined to the current directory when relative, with `.` and `..` resolved textually.
pub(crate) fn absolute(dir: &Path) -> std::io::Result<PathBuf> {
    let mut path = if dir.is_absolute() {
        PathBuf::new()
    } else {
        std::env::current_dir()?
    };
    for component in dir.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                path.pop();
            }
            other => path.push(other),
        }
    }
    Ok(path)
}

/// Reads `path` as a TOML table.
pub(crate) fn read_table(path: &Path) -> Result<toml::Table, ConfigError> {
    let content = fs::read_to_string(path).map_err(|error| ConfigError::Read {
        path: path.to_path_buf(),
        message: error.to_string(),
    })?;
    content
        .parse::<toml::Table>()
        .map_err(|error| ConfigError::Toml {
            path: path.to_path_buf(),
            message: error.to_string(),
        })
}

pub(crate) fn read_requires_python(
    path: &Path,
    default: PythonVersion,
) -> Result<Option<PythonVersion>, ConfigError> {
    requires_python_of(path, &read_table(path)?, default)
}

/// The lower bound of `[project].requires-python` in `table`, the parsed content of `path`.
pub(crate) fn requires_python_of(
    path: &Path,
    table: &toml::Table,
    default: PythonVersion,
) -> Result<Option<PythonVersion>, ConfigError> {
    let Some(value) = table
        .get("project")
        .and_then(toml::Value::as_table)
        .and_then(|project| project.get("requires-python"))
    else {
        return Ok(None);
    };
    let invalid = |value: String| ConfigError::RequiresPython {
        path: path.to_path_buf(),
        value,
    };
    let Some(specifier) = value.as_str() else {
        return Err(invalid(value.type_str().to_string()));
    };
    parse_requires_python(specifier, default).map_err(|_| invalid(specifier.to_string()))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Component, Path, PathBuf};

    use knar_python::ast::PythonVersion;
    use tempfile::TempDir;

    use super::{ConfigError, InvalidRequiresPython, parse_requires_python, requires_python};

    // parse_requires_python

    const PY30: PythonVersion = PythonVersion { major: 3, minor: 0 };
    const PY40: PythonVersion = PythonVersion { major: 4, minor: 0 };
    const PY3_255: PythonVersion = PythonVersion {
        major: 3,
        minor: 255,
    };

    #[test]
    fn parse_gives_the_lower_bound() {
        let cases: &[(&str, Option<PythonVersion>)] = &[
            // Each operator.
            (">=3.8", Some(PythonVersion::PY38)),
            ("~=3.10", Some(PythonVersion::PY310)),
            ("~=3.10.2", Some(PythonVersion::PY310)),
            ("==3.11", Some(PythonVersion::PY311)),
            ("==3.11.4", Some(PythonVersion::PY311)),
            ("===3.11", Some(PythonVersion::PY311)),
            (">3.9", Some(PythonVersion::PY39)),
            ("<4", None),
            ("<=3.12", None),
            ("!=3.9", None),
            // Whitespace.
            (">= 3.12", Some(PythonVersion::PY312)),
            (">=   3.12", Some(PythonVersion::PY312)),
            ("  >=3.8  ", Some(PythonVersion::PY38)),
            (">=3.8 , <4", Some(PythonVersion::PY38)),
            (">=3.8,\t<4", Some(PythonVersion::PY38)),
            // The `.*` suffix, after `==` and `!=`.
            ("==3.11.*", Some(PythonVersion::PY311)),
            ("!=3.9.*", None),
            ("==3.*", Some(PY30)),
            // A longer version keeps major.minor; a shorter one means minor 0.
            (">=3.9.2", Some(PythonVersion::PY39)),
            (">=3.0", Some(PY30)),
            (">=3", Some(PY30)),
            (">3", Some(PY30)),
            (">=4", Some(PY40)),
            (">=3.255", Some(PY3_255)),
            // Several clauses: the highest lower bound, in any order.
            (">=3.8, <4", Some(PythonVersion::PY38)),
            ("<4,>=3.8", Some(PythonVersion::PY38)),
            (">=3.8,>=3.11", Some(PythonVersion::PY311)),
            (">=3.11,>=3.8", Some(PythonVersion::PY311)),
            (">=3.8,<4,!=3.9.*", Some(PythonVersion::PY38)),
            ("==3.11.*,>=3.8", Some(PythonVersion::PY311)),
            (">3.9,>=3.8", Some(PythonVersion::PY39)),
            // No lower bound.
            ("<4,!=3.9", None),
            ("<=3.12,<4", None),
            ("", None),
            ("   ", None),
        ];
        for (value, expected) in cases {
            assert_eq!(
                parse_requires_python(value, PythonVersion::PY310),
                Ok(*expected),
                "requires-python {value:?}"
            );
        }
    }

    #[test]
    fn parse_rejects_what_is_not_a_specifier_set_with_the_whole_value() {
        let values = [
            "3.10",
            ">=foo",
            ">=3.10rc1",
            "=>3.8",
            ">=3.8,",
            ",>=3.8",
            ">=3.8,,<4",
            ">=3.256",
            ">=",
            "~3.8",
            ">=3.8.*",
            "<4.*",
            ">=3..8",
            ">=3.8,3.10",
            "<4,>=foo",
            ">=3.8 <4",
            "python>=3.8",
        ];
        for value in values {
            assert_eq!(
                parse_requires_python(value, PythonVersion::PY310),
                Err(InvalidRequiresPython(value.to_string())),
                "requires-python {value:?}"
            );
        }
    }

    // parse_requires_python: no lower bound, the default (3.10) decides

    fn parse_with_default(value: &str) -> Option<PythonVersion> {
        parse_requires_python(value, PythonVersion::PY310).expect("a valid specifier set")
    }

    #[test]
    fn an_upper_bound_below_the_default_gives_the_highest_allowed_minor() {
        assert_eq!(parse_with_default("<3.10"), Some(PythonVersion::PY39));
    }

    #[test]
    fn an_inclusive_upper_bound_below_the_default_is_that_minor() {
        assert_eq!(parse_with_default("<=3.9"), Some(PythonVersion::PY39));
    }

    #[test]
    fn an_inclusive_upper_bound_of_3_8_gives_3_8() {
        assert_eq!(parse_with_default("<=3.8"), Some(PythonVersion::PY38));
    }

    #[test]
    fn an_excluded_default_minor_with_a_bound_above_it_gives_the_minor_below() {
        assert_eq!(
            parse_with_default("!=3.10.*,<3.11"),
            Some(PythonVersion::PY39)
        );
    }

    #[test]
    fn an_upper_bound_with_a_patch_of_the_default_still_allows_the_default() {
        assert_eq!(parse_with_default("<3.10.1"), None);
    }

    #[test]
    fn an_upper_bound_of_the_next_major_allows_the_default() {
        assert_eq!(parse_with_default("<4"), None);
    }

    #[test]
    fn excluding_only_the_default_minors_releases_allows_a_later_minor() {
        assert_eq!(parse_with_default("!=3.10.*"), None);
    }

    #[test]
    fn excluding_one_release_of_the_default_minor_still_allows_it() {
        assert_eq!(parse_with_default("!=3.10"), None);
    }

    #[test]
    fn a_lower_bound_wins_over_an_upper_bound_below_the_default() {
        assert_eq!(parse_with_default(">=3.8,<3.10"), Some(PythonVersion::PY38));
    }

    #[test]
    fn a_lower_bound_above_the_default_is_returned_as_is() {
        assert_eq!(parse_with_default(">=3.12"), Some(PythonVersion::PY312));
    }

    #[test]
    fn an_upper_bound_of_3_10_0_excludes_the_default_minor() {
        assert_eq!(parse_with_default("<3.10.0"), Some(PythonVersion::PY39));
    }

    #[test]
    fn a_specifier_that_allows_no_3_x_gives_3_0() {
        assert_eq!(parse_with_default("<3.0"), Some(PY30));
    }

    #[test]
    fn the_default_is_a_parameter_not_a_constant() {
        assert_eq!(
            parse_requires_python("<3.12", PythonVersion::PY312),
            Ok(Some(PythonVersion::PY311))
        );
        assert_eq!(
            parse_requires_python("<3.12", PythonVersion::PY310),
            Ok(None)
        );
    }

    #[test]
    fn invalid_requires_python_displays_the_value() {
        assert_eq!(
            InvalidRequiresPython(">=foo".to_string()).to_string(),
            "invalid requires-python specifier `>=foo`"
        );
    }

    // requires_python

    /// A temporary directory. The default `tempdir()` name starts with a dot, so the prefix is set.
    fn project() -> TempDir {
        tempfile::Builder::new()
            .prefix("knar-config-")
            .tempdir()
            .expect("create a temporary directory")
    }

    fn write_pyproject(dir: &Path, content: &str) -> PathBuf {
        fs::create_dir_all(dir).expect("create the directory");
        let path = dir.join("pyproject.toml");
        fs::write(&path, content).expect("write pyproject.toml");
        path
    }

    fn requires(dir: &Path) -> Option<PythonVersion> {
        requires_python(dir, PythonVersion::PY310).expect("requires-python is read")
    }

    const PYPROJECT_38: &str = "[project]\nname = \"demo\"\nrequires-python = \">=3.8\"\n";

    #[test]
    fn reads_the_pyproject_in_the_directory() {
        let root = project();
        write_pyproject(root.path(), PYPROJECT_38);
        assert_eq!(requires(root.path()), Some(PythonVersion::PY38));
    }

    #[test]
    fn takes_the_lower_bound_of_the_specifier_set() {
        let root = project();
        write_pyproject(root.path(), "[project]\nrequires-python = \">=3.9, <4\"\n");
        assert_eq!(requires(root.path()), Some(PythonVersion::PY39));
    }

    #[test]
    fn a_specifier_without_a_lower_bound_gives_none() {
        let root = project();
        write_pyproject(root.path(), "[project]\nrequires-python = \"<4\"\n");
        assert_eq!(requires(root.path()), None);
    }

    #[test]
    fn a_specifier_below_the_default_with_no_lower_bound_gives_the_highest_allowed_minor() {
        let root = project();
        write_pyproject(root.path(), "[project]\nrequires-python = \"<3.10\"\n");
        assert_eq!(requires(root.path()), Some(PythonVersion::PY39));
    }

    #[test]
    fn walks_up_to_a_pyproject_in_a_parent_directory() {
        let root = project();
        write_pyproject(root.path(), PYPROJECT_38);
        let nested = root.path().join("src/pkg/sub");
        fs::create_dir_all(&nested).expect("create nested directories");
        assert_eq!(requires(&nested), Some(PythonVersion::PY38));
    }

    #[test]
    fn the_nearest_pyproject_wins() {
        let root = project();
        write_pyproject(root.path(), PYPROJECT_38);
        let inner = root.path().join("packages/inner");
        write_pyproject(&inner, "[project]\nrequires-python = \">=3.12\"\n");
        let deeper = inner.join("src/inner");
        fs::create_dir_all(&deeper).expect("create nested directories");
        assert_eq!(requires(&inner), Some(PythonVersion::PY312));
        assert_eq!(requires(&deeper), Some(PythonVersion::PY312));
        assert_eq!(requires(root.path()), Some(PythonVersion::PY38));
    }

    #[test]
    fn the_nearest_pyproject_without_requires_python_stops_the_search() {
        let root = project();
        write_pyproject(root.path(), PYPROJECT_38);
        let inner = root.path().join("inner");
        write_pyproject(&inner, "[project]\nname = \"inner\"\n");
        assert_eq!(requires(&inner), None);
        assert_eq!(requires(&inner.join("src")), None);
    }

    #[test]
    fn a_pyproject_without_a_project_table_gives_none() {
        let root = project();
        write_pyproject(root.path(), "[tool.knar]\nselect = [\"KNR001\"]\n");
        assert_eq!(requires(root.path()), None);
    }

    #[test]
    fn a_pyproject_without_a_project_table_stops_the_search() {
        let root = project();
        write_pyproject(root.path(), PYPROJECT_38);
        let inner = root.path().join("inner");
        write_pyproject(&inner, "[tool.knar]\nselect = [\"KNR001\"]\n");
        assert_eq!(requires(&inner), None);
    }

    #[test]
    fn no_pyproject_in_the_tree_gives_none() {
        // The temporary directory sits under the system temp directory: no pyproject.toml is
        // expected in it or in any of its parents.
        let root = project();
        assert_eq!(requires(root.path()), None);
    }

    #[test]
    fn invalid_toml_is_a_toml_error_that_starts_with_the_path() {
        let root = project();
        let path = write_pyproject(root.path(), "[project\nrequires-python = \n");
        let error =
            requires_python(root.path(), PythonVersion::PY310).expect_err("the TOML is invalid");
        match &error {
            ConfigError::Toml { path: reported, .. } => assert_eq!(reported, &path),
            other => panic!("expected ConfigError::Toml, got {other:?}"),
        }
        let shown = error.to_string();
        assert!(
            shown.starts_with(&path.display().to_string()),
            "message {shown:?} does not start with {}",
            path.display()
        );
        assert!(shown.contains("Invalid TOML"), "message {shown:?}");
    }

    #[test]
    fn invalid_toml_in_the_nearest_pyproject_is_an_error_even_with_a_valid_parent() {
        let root = project();
        write_pyproject(root.path(), PYPROJECT_38);
        let inner = root.path().join("inner");
        write_pyproject(&inner, "not = [valid");
        let error =
            requires_python(&inner, PythonVersion::PY310).expect_err("the nearest TOML is invalid");
        assert!(matches!(error, ConfigError::Toml { .. }), "{error:?}");
    }

    #[test]
    fn a_requires_python_that_is_not_a_string_is_an_error() {
        let root = project();
        let path = write_pyproject(root.path(), "[project]\nrequires-python = 3.10\n");
        let error = requires_python(root.path(), PythonVersion::PY310)
            .expect_err("a float is not a specifier");
        match &error {
            ConfigError::RequiresPython {
                path: reported,
                value,
            } => {
                assert_eq!(reported, &path);
                assert!(!value.is_empty(), "the value names the TOML type");
            }
            other => panic!("expected ConfigError::RequiresPython, got {other:?}"),
        }
        let shown = error.to_string();
        assert!(
            shown.starts_with(&path.display().to_string()),
            "message {shown:?} does not start with {}",
            path.display()
        );
    }

    #[test]
    fn an_invalid_specifier_is_an_error_carrying_the_raw_string() {
        let root = project();
        let path = write_pyproject(root.path(), "[project]\nrequires-python = \"3.10\"\n");
        let error =
            requires_python(root.path(), PythonVersion::PY310).expect_err("`3.10` has no operator");
        match &error {
            ConfigError::RequiresPython {
                path: reported,
                value,
            } => {
                assert_eq!(reported, &path);
                assert_eq!(value, "3.10");
            }
            other => panic!("expected ConfigError::RequiresPython, got {other:?}"),
        }
        assert_eq!(
            error.to_string(),
            format!("{}: Invalid `requires-python`: 3.10", path.display())
        );
    }

    #[test]
    fn a_relative_directory_is_resolved_against_the_current_directory() {
        // The process working directory is left alone: the relative path climbs from it to the
        // root with `..` and then down to the temporary directory.
        let root = project();
        write_pyproject(root.path(), PYPROJECT_38);
        let cwd = std::env::current_dir().expect("the current directory exists");
        let mut relative = PathBuf::new();
        for component in cwd.components() {
            if matches!(component, Component::Normal(_)) {
                relative.push("..");
            }
        }
        for component in root.path().components() {
            if let Component::Normal(name) = component {
                relative.push(name);
            }
        }
        assert!(relative.is_relative());
        assert_eq!(requires(&relative), Some(PythonVersion::PY38));
    }
}
