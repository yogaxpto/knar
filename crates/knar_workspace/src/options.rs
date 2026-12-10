//! Parsing and validating the settings of `knar.toml` and `[tool.knar]`.

use std::path::Path;

use knar_linter::{ChainOptions, PythonVersion, Rule, RuleOptions};
use toml::{Table, Value};

use crate::ConfigError;

/// The validated settings of one config file.
#[derive(Debug, Default)]
pub(crate) struct Options {
    /// What precedes the key of a setting in error messages: `tool.knar.` or nothing.
    pub key_prefix: &'static str,
    pub target_version: Option<PythonVersion>,
    /// `None` when the file does not set `select`.
    pub select: Option<Vec<String>>,
    pub ignore: Vec<String>,
    /// `None` when the file does not set `exclude`.
    pub exclude: Option<Vec<String>>,
    pub extend_exclude: Vec<String>,
    /// Glob and selectors, in file order.
    pub per_file_ignores: Vec<(String, Vec<String>)>,
    pub rule_options: RuleOptions,
}

/// The target versions a config file may name.
const TARGET_VERSIONS: [(&str, PythonVersion); 8] = [
    ("py37", PythonVersion::PY37),
    ("py38", PythonVersion::PY38),
    ("py39", PythonVersion::PY39),
    ("py310", PythonVersion::PY310),
    ("py311", PythonVersion::PY311),
    ("py312", PythonVersion::PY312),
    ("py313", PythonVersion::PY313),
    ("py314", PythonVersion::PY314),
];

/// The fewest arms a `min-branches` option may ask for.
const MIN_MIN_BRANCHES: i64 = 2;

/// Where an error is reported: the file and the prefix of every key path.
struct Context<'a> {
    path: &'a Path,
    prefix: &'a str,
}

impl Context<'_> {
    /// The key path of `segments`: the prefix and the segments joined by `.`.
    fn key(&self, segments: &[&str]) -> String {
        let mut parts = Vec::with_capacity(segments.len() + 1);
        if !self.prefix.is_empty() {
            parts.push(self.prefix);
        }
        parts.extend_from_slice(segments);
        parts.join(".")
    }

    fn error(&self, segments: &[&str], message: impl Into<String>) -> ConfigError {
        ConfigError::Invalid {
            path: self.path.to_path_buf(),
            key: self.key(segments),
            message: message.into(),
        }
    }

    fn expected(&self, segments: &[&str], kind: &str, found: &Value) -> ConfigError {
        self.error(
            segments,
            format!("expected {kind}, found {}", found.type_str()),
        )
    }
}

/// The settings of `[tool.knar]` in the parsed `pyproject.toml` at `path`; `None` when it has none.
pub(crate) fn from_pyproject(table: &Table, path: &Path) -> Result<Option<Options>, ConfigError> {
    let context = Context { path, prefix: "" };
    let Some(tool) = table.get("tool") else {
        return Ok(None);
    };
    let tool = as_table(tool, &context, &["tool"])?;
    let Some(knar) = tool.get("knar") else {
        return Ok(None);
    };
    let knar = as_table(knar, &context, &["tool", "knar"])?;
    parse(knar, path, "tool.knar").map(|options| {
        Some(Options {
            key_prefix: "tool.knar.",
            ..options
        })
    })
}

/// The settings of the parsed `knar.toml` at `path`.
pub(crate) fn from_knar_toml(table: &Table, path: &Path) -> Result<Options, ConfigError> {
    parse(table, path, "")
}

fn parse(table: &Table, path: &Path, prefix: &str) -> Result<Options, ConfigError> {
    let context = Context { path, prefix };
    let mut options = Options::default();
    for (name, value) in table {
        let key = [name.as_str()];
        match name.as_str() {
            "target-version" => options.target_version = Some(target_version(value, &context)?),
            "select" => options.select = Some(selectors(value, &context, &key)?),
            "ignore" => options.ignore = selectors(value, &context, &key)?,
            "exclude" => options.exclude = Some(strings(value, &context, &key)?),
            "extend-exclude" => options.extend_exclude = strings(value, &context, &key)?,
            "per-file-ignores" => {
                options.per_file_ignores = per_file_ignores(value, &context)?;
            }
            "rules" => options.rule_options = rule_options(value, &context)?,
            _ => return Err(context.error(&key, "unknown key")),
        }
    }
    Ok(options)
}

fn as_table<'a>(
    value: &'a Value,
    context: &Context,
    segments: &[&str],
) -> Result<&'a Table, ConfigError> {
    value
        .as_table()
        .ok_or_else(|| context.expected(segments, "a table", value))
}

fn target_version(value: &Value, context: &Context) -> Result<PythonVersion, ConfigError> {
    let key = ["target-version"];
    let text = value
        .as_str()
        .ok_or_else(|| context.expected(&key, "a string", value))?;
    TARGET_VERSIONS
        .iter()
        .find(|(name, _)| *name == text)
        .map(|&(_, version)| version)
        .ok_or_else(|| {
            context.error(
                &key,
                format!("invalid target version `{text}`, expected py37 to py314"),
            )
        })
}

/// An array of strings.
fn strings(
    value: &Value,
    context: &Context,
    segments: &[&str],
) -> Result<Vec<String>, ConfigError> {
    let items = value
        .as_array()
        .ok_or_else(|| context.expected(segments, "an array of strings", value))?;
    items
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_owned)
                .ok_or_else(|| context.expected(segments, "an array of strings", item))
        })
        .collect()
}

/// An array of rule selectors, each naming at least one rule.
fn selectors(
    value: &Value,
    context: &Context,
    segments: &[&str],
) -> Result<Vec<String>, ConfigError> {
    let selectors = strings(value, context, segments)?;
    for selector in &selectors {
        if Rule::matching(selector).is_empty() {
            return Err(context.error(segments, format!("unknown rule selector `{selector}`")));
        }
    }
    Ok(selectors)
}

fn per_file_ignores(
    value: &Value,
    context: &Context,
) -> Result<Vec<(String, Vec<String>)>, ConfigError> {
    let table = as_table(value, context, &["per-file-ignores"])?;
    table
        .iter()
        .map(|(pattern, value)| {
            let key = ["per-file-ignores", pattern.as_str()];
            Ok((pattern.clone(), selectors(value, context, &key)?))
        })
        .collect()
}

fn rule_options(value: &Value, context: &Context) -> Result<RuleOptions, ConfigError> {
    let mut options = RuleOptions::default();
    for (name, value) in as_table(value, context, &["rules"])? {
        let key = ["rules", name.as_str()];
        let Some(rule) = Rule::from_name(name) else {
            return Err(context.error(&key, "unknown rule"));
        };
        for (option, value) in as_table(value, context, &key)? {
            let option_key = ["rules", name.as_str(), option.as_str()];
            let chain = match (rule, option.as_str()) {
                (Rule::IfChainToMatch, "min-branches") => &mut options.if_chain_to_match,
                (Rule::IsinstanceChainToMatch, "min-branches") => {
                    &mut options.isinstance_chain_to_match
                }
                _ => return Err(context.error(&option_key, "unknown key")),
            };
            *chain = ChainOptions {
                min_branches: min_branches(value, context, &option_key)?,
            };
        }
    }
    Ok(options)
}

fn min_branches(value: &Value, context: &Context, segments: &[&str]) -> Result<usize, ConfigError> {
    let number = value
        .as_integer()
        .ok_or_else(|| context.expected(segments, "an integer", value))?;
    if number < MIN_MIN_BRANCHES {
        return Err(context.error(
            segments,
            format!("must be at least {MIN_MIN_BRANCHES}, found {number}"),
        ));
    }
    usize::try_from(number).map_err(|_| context.error(segments, "is too large"))
}
