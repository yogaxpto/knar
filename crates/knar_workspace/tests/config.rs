//! Config resolution: finding a file's `knar.toml` or `[tool.knar]`, validating it, and turning it
//! into a `LinterSettings` (phase 1, contract C-W).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use knar_linter::{LinterSettings, PythonVersion, Rule, RuleSet};
use knar_workspace::{CliOverrides, ConfigError, DEFAULT_EXCLUDE, ProjectConfig, Resolver};
use tempfile::TempDir;

// Helpers

/// A temporary directory. The default `tempdir()` name starts with a dot, so the prefix is set.
fn project() -> TempDir {
    tempfile::Builder::new()
        .prefix("knar-config-")
        .tempdir()
        .expect("create a temporary directory")
}

/// Writes `rel` under `dir` (creating its parents) and returns its path.
fn write(dir: &Path, rel: &str, content: &str) -> PathBuf {
    let path = dir.join(rel);
    fs::create_dir_all(path.parent().expect("a parent directory")).expect("create directories");
    fs::write(&path, content).expect("write the file");
    path
}

fn mkdir(dir: &Path, rel: &str) -> PathBuf {
    let path = dir.join(rel);
    fs::create_dir_all(&path).expect("create the directory");
    path
}

fn resolve_with(resolver: &Resolver, dir: &Path) -> Arc<ProjectConfig> {
    resolver
        .resolve(dir)
        .unwrap_or_else(|err| panic!("config of {} resolves: {err}", dir.display()))
}

fn resolve(dir: &Path) -> Arc<ProjectConfig> {
    resolve_with(&Resolver::default(), dir)
}

/// The error of a config that must not resolve.
fn resolve_err(resolver: &Resolver, dir: &Path) -> ConfigError {
    match resolver.resolve(dir) {
        Ok(_) => panic!("config of {} should not resolve", dir.display()),
        Err(err) => err,
    }
}

/// The settings of the file `rel` under `root`, with the config found from the file's directory.
fn settings_with(resolver: &Resolver, root: &Path, rel: &str) -> LinterSettings {
    let file = root.join(rel);
    let dir = file.parent().expect("a parent directory").to_path_buf();
    fs::create_dir_all(&dir).expect("create the directory");
    resolve_with(resolver, &dir).settings_for(&file)
}

fn settings(root: &Path, rel: &str) -> LinterSettings {
    settings_with(&Resolver::default(), root, rel)
}

fn resolver(cli: CliOverrides) -> Resolver {
    Resolver::new(cli)
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

/// The codes of the enabled rules, in registry order.
fn codes(settings: &LinterSettings) -> Vec<&'static str> {
    settings
        .rules
        .iter()
        .map(|rule| rule.code().as_str())
        .collect()
}

/// What a config error says: path, key path and message.
fn invalid(err: ConfigError) -> (PathBuf, String, String) {
    match err {
        ConfigError::Invalid { path, key, message } => (path, key, message),
        other => panic!("expected ConfigError::Invalid, got {other:?}"),
    }
}

/// The fields of the one `Invalid` error that a `knar.toml` with `body` gives.
fn knar_toml_error(body: &str) -> (PathBuf, String, String, String) {
    let root = project();
    let path = write(root.path(), "knar.toml", body);
    let err = resolve_err(&Resolver::default(), root.path());
    let display = err.to_string();
    let (error_path, key, message) = invalid(err);
    assert_eq!(error_path, path, "the error names the config file");
    (error_path, key, message, display)
}

/// The same for a `pyproject.toml` whose `[tool.knar]` section is `body`.
fn pyproject_error(body: &str) -> (PathBuf, String, String, String) {
    let root = project();
    let path = write(root.path(), "pyproject.toml", body);
    let err = resolve_err(&Resolver::default(), root.path());
    let display = err.to_string();
    let (error_path, key, message) = invalid(err);
    assert_eq!(error_path, path, "the error names the config file");
    (error_path, key, message, display)
}

// 1. Discovery

#[test]
fn a_knar_toml_is_found_from_its_own_directory() {
    let root = project();
    let path = write(root.path(), "knar.toml", "select = [\"KNR001\"]\n");
    let config = resolve(root.path());
    assert_eq!(config.path(), Some(path.as_path()));
    assert_eq!(
        codes(&config.settings_for(&root.path().join("a.py"))),
        ["KNR001"]
    );
}

#[test]
fn a_knar_toml_is_found_from_a_nested_directory() {
    let root = project();
    let path = write(root.path(), "knar.toml", "ignore = [\"KNR001\"]\n");
    let nested = mkdir(root.path(), "src/pkg");
    let config = resolve(&nested);
    assert_eq!(config.path(), Some(path.as_path()));
    assert_eq!(
        codes(&config.settings_for(&nested.join("a.py"))),
        ["KNR002"]
    );
}

#[test]
fn a_pyproject_with_tool_knar_is_found() {
    let root = project();
    let path = write(
        root.path(),
        "pyproject.toml",
        "[tool.knar]\nselect = [\"KNR002\"]\n",
    );
    let config = resolve(root.path());
    assert_eq!(config.path(), Some(path.as_path()));
    assert_eq!(
        codes(&config.settings_for(&root.path().join("a.py"))),
        ["KNR002"]
    );
}

#[test]
fn knar_toml_wins_over_the_pyproject_in_the_same_directory() {
    let root = project();
    let knar = write(root.path(), "knar.toml", "ignore = [\"KNR001\"]\n");
    write(
        root.path(),
        "pyproject.toml",
        "[project]\nname = \"demo\"\nrequires-python = \">=3.8\"\n\n[tool.knar]\nignore = [\"KNR002\"]\n",
    );
    let config = resolve(root.path());
    assert_eq!(config.path(), Some(knar.as_path()));
    let settings = config.settings_for(&root.path().join("a.py"));
    assert_eq!(
        codes(&settings),
        ["KNR002"],
        "the knar.toml ignore applies, the pyproject [tool.knar] ignore does not"
    );
    assert_eq!(
        settings.target_version,
        PythonVersion::PY38,
        "requires-python is still read from the pyproject of that directory"
    );
}

#[test]
fn a_pyproject_tool_knar_beside_a_knar_toml_is_not_validated() {
    let root = project();
    write(root.path(), "knar.toml", "ignore = [\"KNR001\"]\n");
    write(
        root.path(),
        "pyproject.toml",
        "[tool.knar]\nno-such-key = 1\n",
    );
    let config = resolve(root.path());
    assert_eq!(
        codes(&config.settings_for(&root.path().join("a.py"))),
        ["KNR002"]
    );
}

#[test]
fn a_nested_knar_toml_under_a_pyproject_tool_knar_wins_and_nothing_is_merged() {
    let root = project();
    let outer = write(
        root.path(),
        "pyproject.toml",
        "[project]\nrequires-python = \">=3.8\"\n\n[tool.knar]\nignore = [\"KNR002\"]\n",
    );
    let nested_dir = mkdir(root.path(), "sub");
    let inner = write(&nested_dir, "knar.toml", "ignore = [\"KNR001\"]\n");

    let nested = resolve(&nested_dir);
    assert_eq!(nested.path(), Some(inner.as_path()));
    let settings = nested.settings_for(&nested_dir.join("a.py"));
    assert_eq!(
        codes(&settings),
        ["KNR002"],
        "only the nested ignore applies: a merge would drop both rules"
    );
    assert_eq!(
        settings.target_version,
        PythonVersion::PY310,
        "the outer requires-python is not read for the nested config"
    );

    let outer_config = resolve(root.path());
    assert_eq!(outer_config.path(), Some(outer.as_path()));
    assert_eq!(
        codes(&outer_config.settings_for(&root.path().join("a.py"))),
        ["KNR001"]
    );
}

#[test]
fn a_pyproject_without_tool_knar_gives_defaults_and_stops_the_walk() {
    let root = project();
    write(root.path(), "knar.toml", "ignore = [\"KNR001\"]\n");
    let inner = mkdir(root.path(), "sub");
    write(
        &inner,
        "pyproject.toml",
        "[project]\nname = \"demo\"\nrequires-python = \">=3.9\"\n",
    );
    let config = resolve(&inner);
    let settings = config.settings_for(&inner.join("a.py"));
    assert_eq!(
        codes(&settings),
        ["KNR001", "KNR002"],
        "the outer knar.toml is not reached"
    );
    assert_eq!(settings.target_version, PythonVersion::PY39);
}

#[test]
fn no_config_anywhere_gives_no_path_and_the_defaults() {
    let root = project();
    let dir = mkdir(root.path(), "a/b");
    let config = resolve(&dir);
    assert_eq!(config.path(), None);
    assert_eq!(
        config.settings_for(&dir.join("a.py")),
        LinterSettings::default()
    );
}

#[test]
fn an_invalid_knar_toml_is_a_toml_error_naming_the_file() {
    let root = project();
    let path = write(root.path(), "knar.toml", "select = [\n");
    let err = resolve_err(&Resolver::default(), root.path());
    let display = err.to_string();
    match err {
        ConfigError::Toml {
            path: error_path, ..
        } => assert_eq!(error_path, path),
        other => panic!("expected ConfigError::Toml, got {other:?}"),
    }
    assert!(display.contains("knar.toml"), "{display}");
    assert!(
        display.starts_with(&path.display().to_string()),
        "{display}"
    );
}

#[test]
fn two_directories_under_one_config_share_the_same_arc() {
    let root = project();
    write(root.path(), "knar.toml", "ignore = [\"KNR001\"]\n");
    let a = mkdir(root.path(), "a");
    let b = mkdir(root.path(), "b/deep");
    let resolver = Resolver::default();
    let first = resolve_with(&resolver, &a);
    let second = resolve_with(&resolver, &b);
    let again = resolve_with(&resolver, &a);
    let at_root = resolve_with(&resolver, root.path());
    assert!(Arc::ptr_eq(&first, &second));
    assert!(Arc::ptr_eq(&first, &again));
    assert!(Arc::ptr_eq(&first, &at_root));
}

#[test]
fn directories_under_different_configs_do_not_share_an_arc() {
    let root = project();
    write(root.path(), "knar.toml", "ignore = [\"KNR001\"]\n");
    let inner = mkdir(root.path(), "inner");
    write(&inner, "knar.toml", "ignore = [\"KNR002\"]\n");
    let resolver = Resolver::default();
    let outer_config = resolve_with(&resolver, root.path());
    let inner_config = resolve_with(&resolver, &inner);
    assert!(!Arc::ptr_eq(&outer_config, &inner_config));
}

#[test]
fn a_resolver_can_be_shared_between_threads() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Resolver>();
}

// 2. target-version

#[test]
fn every_target_version_from_py37_to_py314_is_accepted() {
    let versions = [
        ("py37", PythonVersion::PY37),
        ("py38", PythonVersion::PY38),
        ("py39", PythonVersion::PY39),
        ("py310", PythonVersion::PY310),
        ("py311", PythonVersion::PY311),
        ("py312", PythonVersion::PY312),
        ("py313", PythonVersion::PY313),
        ("py314", PythonVersion::PY314),
    ];
    for (text, expected) in versions {
        let root = project();
        write(
            root.path(),
            "knar.toml",
            &format!("target-version = \"{text}\"\n"),
        );
        assert_eq!(
            settings(root.path(), "a.py").target_version,
            expected,
            "{text}"
        );
    }
}

#[test]
fn target_version_in_a_pyproject_tool_knar_is_accepted() {
    let root = project();
    write(
        root.path(),
        "pyproject.toml",
        "[tool.knar]\ntarget-version = \"py312\"\n",
    );
    assert_eq!(
        settings(root.path(), "a.py").target_version,
        PythonVersion::PY312
    );
}

#[test]
fn target_version_defaults_to_py310() {
    let root = project();
    write(root.path(), "knar.toml", "select = [\"ALL\"]\n");
    assert_eq!(
        settings(root.path(), "a.py").target_version,
        PythonVersion::PY310
    );
}

#[test]
fn requires_python_gives_the_target_version_when_the_config_has_none() {
    let root = project();
    write(root.path(), "knar.toml", "select = [\"ALL\"]\n");
    write(
        root.path(),
        "pyproject.toml",
        "[project]\nrequires-python = \">=3.8\"\n",
    );
    assert_eq!(
        settings(root.path(), "a.py").target_version,
        PythonVersion::PY38
    );
}

#[test]
fn the_config_target_version_beats_requires_python() {
    let root = project();
    write(root.path(), "knar.toml", "target-version = \"py311\"\n");
    write(
        root.path(),
        "pyproject.toml",
        "[project]\nrequires-python = \">=3.8\"\n",
    );
    assert_eq!(
        settings(root.path(), "a.py").target_version,
        PythonVersion::PY311
    );
}

#[test]
fn the_cli_target_version_beats_the_config_and_requires_python() {
    let root = project();
    write(root.path(), "knar.toml", "target-version = \"py311\"\n");
    write(
        root.path(),
        "pyproject.toml",
        "[project]\nrequires-python = \">=3.8\"\n",
    );
    let resolver = resolver(CliOverrides {
        target_version: Some(PythonVersion::PY39),
        ..CliOverrides::default()
    });
    assert_eq!(
        settings_with(&resolver, root.path(), "a.py").target_version,
        PythonVersion::PY39
    );
}

#[test]
fn the_cli_target_version_applies_without_any_config() {
    let root = project();
    let resolver = resolver(CliOverrides {
        target_version: Some(PythonVersion::PY37),
        ..CliOverrides::default()
    });
    assert_eq!(
        settings_with(&resolver, root.path(), "a.py").target_version,
        PythonVersion::PY37
    );
}

#[test]
fn an_invalid_target_version_in_a_pyproject_names_the_tool_knar_key() {
    let (path, key, message, display) = pyproject_error("[tool.knar]\ntarget-version = \"py36\"\n");
    assert_eq!(key, "tool.knar.target-version");
    assert_eq!(
        message,
        "invalid target version `py36`, expected py37 to py314"
    );
    assert_eq!(
        display,
        format!(
            "{}: `tool.knar.target-version`: invalid target version `py36`, expected py37 to py314",
            path.display()
        )
    );
}

#[test]
fn an_invalid_target_version_in_a_knar_toml_names_the_bare_key() {
    let (path, key, _, display) = knar_toml_error("target-version = \"py36\"\n");
    assert_eq!(key, "target-version");
    assert_eq!(
        display,
        format!(
            "{}: `target-version`: invalid target version `py36`, expected py37 to py314",
            path.display()
        )
    );
}

#[test]
fn a_target_version_above_py314_is_invalid() {
    let (_, key, message, _) = knar_toml_error("target-version = \"py315\"\n");
    assert_eq!(key, "target-version");
    assert_eq!(
        message,
        "invalid target version `py315`, expected py37 to py314"
    );
}

#[test]
fn a_target_version_that_is_not_a_string_is_a_type_error() {
    let (_, key, message, _) = knar_toml_error("target-version = 310\n");
    assert_eq!(key, "target-version");
    assert_eq!(message, "expected a string, found integer");
}

// 3. select / ignore

#[test]
fn every_rule_is_selected_by_default() {
    let root = project();
    write(root.path(), "knar.toml", "target-version = \"py310\"\n");
    let settings = settings(root.path(), "a.py");
    assert_eq!(codes(&settings), ["KNR001", "KNR002"]);
    assert_eq!(settings.rules.len(), Rule::all().len());
}

#[test]
fn a_prefix_selects_the_rules_it_starts() {
    let root = project();
    write(root.path(), "knar.toml", "select = [\"KNR0\"]\n");
    assert_eq!(codes(&settings(root.path(), "a.py")), ["KNR001", "KNR002"]);
}

#[test]
fn an_exact_code_selects_one_rule() {
    let root = project();
    write(root.path(), "knar.toml", "select = [\"KNR002\"]\n");
    assert_eq!(codes(&settings(root.path(), "a.py")), ["KNR002"]);
}

#[test]
fn all_selects_every_rule() {
    let root = project();
    write(root.path(), "knar.toml", "select = [\"ALL\"]\n");
    assert_eq!(codes(&settings(root.path(), "a.py")), ["KNR001", "KNR002"]);
}

#[test]
fn an_empty_select_selects_nothing() {
    let root = project();
    write(root.path(), "knar.toml", "select = []\n");
    assert!(settings(root.path(), "a.py").rules.is_empty());
}

#[test]
fn ignore_removes_rules_from_the_default_selection() {
    let root = project();
    write(root.path(), "knar.toml", "ignore = [\"KNR002\"]\n");
    assert_eq!(codes(&settings(root.path(), "a.py")), ["KNR001"]);
}

#[test]
fn an_ignored_prefix_removes_every_rule_it_starts() {
    let root = project();
    write(root.path(), "knar.toml", "ignore = [\"KNR0\"]\n");
    assert!(settings(root.path(), "a.py").rules.is_empty());
}

#[test]
fn ignore_wins_at_equal_specificity() {
    let root = project();
    write(
        root.path(),
        "knar.toml",
        "select = [\"KNR001\"]\nignore = [\"KNR001\"]\n",
    );
    assert!(settings(root.path(), "a.py").rules.is_empty());
}

#[test]
fn ignore_all_wins_over_select_all() {
    let root = project();
    write(
        root.path(),
        "knar.toml",
        "select = [\"ALL\"]\nignore = [\"ALL\"]\n",
    );
    assert!(settings(root.path(), "a.py").rules.is_empty());
}

#[test]
fn a_more_specific_select_beats_a_broader_ignore() {
    let root = project();
    write(
        root.path(),
        "knar.toml",
        "select = [\"KNR001\"]\nignore = [\"KNR0\"]\n",
    );
    assert_eq!(codes(&settings(root.path(), "a.py")), ["KNR001"]);
}

#[test]
fn a_more_specific_ignore_beats_a_broader_select() {
    let root = project();
    write(
        root.path(),
        "knar.toml",
        "select = [\"KNR0\"]\nignore = [\"KNR001\"]\n",
    );
    assert_eq!(codes(&settings(root.path(), "a.py")), ["KNR002"]);
}

#[test]
fn a_more_specific_select_beats_ignore_all() {
    let root = project();
    write(
        root.path(),
        "knar.toml",
        "select = [\"KNR002\"]\nignore = [\"ALL\"]\n",
    );
    assert_eq!(codes(&settings(root.path(), "a.py")), ["KNR002"]);
}

#[test]
fn select_and_ignore_work_in_a_pyproject_too() {
    let root = project();
    write(
        root.path(),
        "pyproject.toml",
        "[tool.knar]\nselect = [\"KNR0\"]\nignore = [\"KNR001\"]\n",
    );
    assert_eq!(codes(&settings(root.path(), "a.py")), ["KNR002"]);
}

#[test]
fn an_unknown_select_selector_is_an_error_naming_it() {
    let (path, key, message, display) = knar_toml_error("select = [\"NOPE1\"]\n");
    assert_eq!(key, "select");
    assert_eq!(message, "unknown rule selector `NOPE1`");
    assert_eq!(
        display,
        format!(
            "{}: `select`: unknown rule selector `NOPE1`",
            path.display()
        )
    );
}

#[test]
fn a_selector_that_matches_no_rule_is_unknown() {
    let (_, key, message, _) = knar_toml_error("select = [\"KNR9\"]\n");
    assert_eq!(key, "select");
    assert_eq!(message, "unknown rule selector `KNR9`");
}

#[test]
fn an_unknown_ignore_selector_is_an_error_with_the_tool_knar_key() {
    let (_, key, message, _) = pyproject_error("[tool.knar]\nignore = [\"KNR001\", \"XYZ\"]\n");
    assert_eq!(key, "tool.knar.ignore");
    assert_eq!(message, "unknown rule selector `XYZ`");
}

#[test]
fn selectors_are_case_sensitive() {
    let (_, key, message, _) = knar_toml_error("ignore = [\"knr001\"]\n");
    assert_eq!(key, "ignore");
    assert_eq!(message, "unknown rule selector `knr001`");
}

// 4. CLI overrides

#[test]
fn cli_select_replaces_the_config_select() {
    let root = project();
    write(root.path(), "knar.toml", "select = [\"KNR001\"]\n");
    let resolver = resolver(CliOverrides {
        select: Some(strings(&["KNR002"])),
        ..CliOverrides::default()
    });
    assert_eq!(
        codes(&settings_with(&resolver, root.path(), "a.py")),
        ["KNR002"]
    );
}

#[test]
fn cli_select_replaces_the_default_selection() {
    let root = project();
    let resolver = resolver(CliOverrides {
        select: Some(strings(&["KNR001"])),
        ..CliOverrides::default()
    });
    assert_eq!(
        codes(&settings_with(&resolver, root.path(), "a.py")),
        ["KNR001"]
    );
}

#[test]
fn cli_select_is_not_cut_down_by_a_broader_config_ignore() {
    let root = project();
    write(root.path(), "knar.toml", "ignore = [\"KNR0\"]\n");
    let resolver = resolver(CliOverrides {
        select: Some(strings(&["KNR001"])),
        ..CliOverrides::default()
    });
    assert_eq!(
        codes(&settings_with(&resolver, root.path(), "a.py")),
        ["KNR001"]
    );
}

#[test]
fn cli_ignore_adds_to_the_config_ignore() {
    let root = project();
    write(root.path(), "knar.toml", "ignore = [\"KNR001\"]\n");
    let resolver = resolver(CliOverrides {
        ignore: strings(&["KNR002"]),
        ..CliOverrides::default()
    });
    assert!(
        settings_with(&resolver, root.path(), "a.py")
            .rules
            .is_empty()
    );
}

#[test]
fn cli_ignore_alone_edits_the_config_selection() {
    let root = project();
    write(root.path(), "knar.toml", "select = [\"KNR0\"]\n");
    let resolver = resolver(CliOverrides {
        ignore: strings(&["KNR001"]),
        ..CliOverrides::default()
    });
    assert_eq!(
        codes(&settings_with(&resolver, root.path(), "a.py")),
        ["KNR002"]
    );
}

#[test]
fn cli_select_and_cli_ignore_layer_by_specificity() {
    let root = project();
    let resolver = resolver(CliOverrides {
        select: Some(strings(&["KNR0"])),
        ignore: strings(&["KNR001"]),
        ..CliOverrides::default()
    });
    assert_eq!(
        codes(&settings_with(&resolver, root.path(), "a.py")),
        ["KNR002"]
    );
}

#[test]
fn cli_extend_select_adds_to_the_config_select() {
    let root = project();
    write(root.path(), "knar.toml", "select = [\"KNR001\"]\n");
    let resolver = resolver(CliOverrides {
        extend_select: strings(&["KNR002"]),
        ..CliOverrides::default()
    });
    assert_eq!(
        codes(&settings_with(&resolver, root.path(), "a.py")),
        ["KNR001", "KNR002"]
    );
}

#[test]
fn cli_extend_select_adds_back_a_rule_a_broader_config_ignore_removed() {
    let root = project();
    write(root.path(), "knar.toml", "ignore = [\"KNR0\"]\n");
    let resolver = resolver(CliOverrides {
        extend_select: strings(&["KNR001"]),
        ..CliOverrides::default()
    });
    assert_eq!(
        codes(&settings_with(&resolver, root.path(), "a.py")),
        ["KNR001"]
    );
}

#[test]
fn cli_extend_select_leaves_other_config_ignores_in_place() {
    let root = project();
    write(root.path(), "knar.toml", "ignore = [\"KNR0\"]\n");
    let resolver = resolver(CliOverrides {
        extend_select: strings(&["KNR002"]),
        ..CliOverrides::default()
    });
    assert_eq!(
        codes(&settings_with(&resolver, root.path(), "a.py")),
        ["KNR002"]
    );
}

#[test]
fn cli_overrides_apply_when_there_is_no_config_file() {
    let root = project();
    let resolver = resolver(CliOverrides {
        ignore: strings(&["KNR001"]),
        ..CliOverrides::default()
    });
    let config = resolve_with(&resolver, root.path());
    assert_eq!(config.path(), None);
    assert_eq!(
        codes(&config.settings_for(&root.path().join("a.py"))),
        ["KNR002"]
    );
}

#[test]
fn per_file_ignores_still_remove_a_cli_extended_rule() {
    let root = project();
    write(
        root.path(),
        "knar.toml",
        "select = []\n\n[per-file-ignores]\n\"tests/*\" = [\"KNR001\"]\n",
    );
    let resolver = resolver(CliOverrides {
        extend_select: strings(&["KNR001", "KNR002"]),
        ..CliOverrides::default()
    });
    assert_eq!(
        codes(&settings_with(&resolver, root.path(), "tests/test_a.py")),
        ["KNR002"]
    );
    assert_eq!(
        codes(&settings_with(&resolver, root.path(), "src/a.py")),
        ["KNR001", "KNR002"]
    );
}

// 5. is_excluded

#[test]
fn the_default_exclude_list_is_the_non_hidden_ruff_defaults() {
    assert_eq!(
        DEFAULT_EXCLUDE,
        [
            "__pypackages__",
            "_build",
            "buck-out",
            "build",
            "dist",
            "node_modules",
            "site-packages",
            "venv",
        ]
    );
}

#[test]
fn every_default_exclude_entry_excludes_a_directory_of_that_name() {
    let root = project();
    write(root.path(), "knar.toml", "select = [\"ALL\"]\n");
    let config = resolve(root.path());
    for entry in DEFAULT_EXCLUDE {
        assert!(
            config.is_excluded(&root.path().join(entry), true),
            "{entry} excluded by default"
        );
        assert!(
            config.is_excluded(&root.path().join("pkg").join(entry), true),
            "pkg/{entry} excluded by default"
        );
    }
    assert!(!config.is_excluded(&root.path().join("src"), true));
}

#[test]
fn the_default_excludes_apply_without_any_config_file() {
    let root = project();
    let config = resolve(root.path());
    assert_eq!(config.path(), None);
    assert!(config.is_excluded(&root.path().join("venv"), true));
    assert!(!config.is_excluded(&root.path().join("src"), true));
}

#[test]
fn a_file_below_an_excluded_directory_is_excluded() {
    let root = project();
    write(root.path(), "knar.toml", "select = [\"ALL\"]\n");
    let config = resolve(root.path());
    assert!(config.is_excluded(&root.path().join("build/lib/a.py"), false));
    assert!(config.is_excluded(&root.path().join("pkg/node_modules/x/y.py"), false));
    assert!(!config.is_excluded(&root.path().join("src/a.py"), false));
}

#[test]
fn exclude_replaces_the_default_list() {
    let root = project();
    write(root.path(), "knar.toml", "exclude = [\"generated\"]\n");
    let config = resolve(root.path());
    assert!(config.is_excluded(&root.path().join("generated"), true));
    assert!(config.is_excluded(&root.path().join("generated/a.py"), false));
    for entry in DEFAULT_EXCLUDE {
        assert!(
            !config.is_excluded(&root.path().join(entry), true),
            "{entry} is no longer excluded"
        );
    }
}

#[test]
fn an_empty_exclude_excludes_nothing() {
    let root = project();
    write(root.path(), "knar.toml", "exclude = []\n");
    let config = resolve(root.path());
    assert!(!config.is_excluded(&root.path().join("venv"), true));
    assert!(!config.is_excluded(&root.path().join("build/a.py"), false));
}

#[test]
fn extend_exclude_adds_to_the_default_list() {
    let root = project();
    write(
        root.path(),
        "knar.toml",
        "extend-exclude = [\"generated\"]\n",
    );
    let config = resolve(root.path());
    assert!(config.is_excluded(&root.path().join("generated"), true));
    for entry in DEFAULT_EXCLUDE {
        assert!(
            config.is_excluded(&root.path().join(entry), true),
            "{entry} is still excluded"
        );
    }
}

#[test]
fn extend_exclude_adds_to_an_explicit_exclude() {
    let root = project();
    write(
        root.path(),
        "knar.toml",
        "exclude = [\"one\"]\nextend-exclude = [\"two\"]\n",
    );
    let config = resolve(root.path());
    assert!(config.is_excluded(&root.path().join("one"), true));
    assert!(config.is_excluded(&root.path().join("two"), true));
    assert!(!config.is_excluded(&root.path().join("build"), true));
}

#[test]
fn a_trailing_slash_pattern_matches_directories_only() {
    let root = project();
    write(root.path(), "knar.toml", "exclude = [\"migrations/\"]\n");
    let config = resolve(root.path());
    assert!(config.is_excluded(&root.path().join("app/migrations"), true));
    assert!(config.is_excluded(&root.path().join("migrations"), true));
    assert!(
        !config.is_excluded(&root.path().join("app/migrations"), false),
        "a file named migrations is not a directory"
    );
    assert!(config.is_excluded(&root.path().join("app/migrations/0001_initial.py"), false));
    assert!(!config.is_excluded(&root.path().join("app/models.py"), false));
}

#[test]
fn a_leading_slash_anchors_a_pattern_at_the_config_directory() {
    let root = project();
    write(root.path(), "knar.toml", "exclude = [\"/top\"]\n");
    let config = resolve(root.path());
    assert!(config.is_excluded(&root.path().join("top"), true));
    assert!(config.is_excluded(&root.path().join("top/a.py"), false));
    assert!(!config.is_excluded(&root.path().join("sub/top"), true));
    assert!(!config.is_excluded(&root.path().join("sub/top/a.py"), false));
}

#[test]
fn a_glob_pattern_matches_files_at_any_depth() {
    let root = project();
    write(root.path(), "knar.toml", "exclude = [\"*_pb2.py\"]\n");
    let config = resolve(root.path());
    assert!(config.is_excluded(&root.path().join("x_pb2.py"), false));
    assert!(config.is_excluded(&root.path().join("a/b/c/x_pb2.py"), false));
    assert!(!config.is_excluded(&root.path().join("a/b/x.py"), false));
    assert!(!config.is_excluded(&root.path().join("a/pb2.py"), false));
}

#[test]
fn a_pattern_with_a_slash_in_the_middle_is_rooted_at_the_config_directory() {
    let root = project();
    write(root.path(), "knar.toml", "exclude = [\"src/gen\"]\n");
    let config = resolve(root.path());
    assert!(config.is_excluded(&root.path().join("src/gen"), true));
    assert!(config.is_excluded(&root.path().join("src/gen/a.py"), false));
    assert!(!config.is_excluded(&root.path().join("other/src/gen"), true));
}

#[test]
fn patterns_are_rooted_at_the_directory_of_the_config_file() {
    let root = project();
    let inner = mkdir(root.path(), "project");
    write(&inner, "knar.toml", "exclude = [\"/top\"]\n");
    let config = resolve(&inner);
    assert!(config.is_excluded(&inner.join("top"), true));
    assert!(!config.is_excluded(&root.path().join("top"), true));
    assert!(!config.is_excluded(&inner.join("project/top"), true));
}

#[test]
fn patterns_in_a_pyproject_are_rooted_at_its_directory() {
    let root = project();
    write(
        root.path(),
        "pyproject.toml",
        "[tool.knar]\nextend-exclude = [\"/vendor\"]\n",
    );
    let config = resolve(root.path());
    assert!(config.is_excluded(&root.path().join("vendor"), true));
    assert!(config.is_excluded(&root.path().join("vendor/x.py"), false));
    assert!(!config.is_excluded(&root.path().join("pkg/vendor"), true));
}

#[test]
fn a_negated_pattern_re_includes_a_path() {
    let root = project();
    write(
        root.path(),
        "knar.toml",
        "exclude = [\"*_pb2.py\", \"!keep_pb2.py\"]\n",
    );
    let config = resolve(root.path());
    assert!(config.is_excluded(&root.path().join("a_pb2.py"), false));
    assert!(!config.is_excluded(&root.path().join("keep_pb2.py"), false));
}

// 6. per-file-ignores

#[test]
fn per_file_ignores_drop_rules_for_matching_files_only() {
    let root = project();
    write(
        root.path(),
        "knar.toml",
        "[per-file-ignores]\n\"tests/*\" = [\"KNR001\"]\n",
    );
    assert_eq!(codes(&settings(root.path(), "tests/test_a.py")), ["KNR002"]);
    assert_eq!(
        codes(&settings(root.path(), "src/a.py")),
        ["KNR001", "KNR002"]
    );
    assert_eq!(codes(&settings(root.path(), "a.py")), ["KNR001", "KNR002"]);
}

#[test]
fn a_per_file_ignore_prefix_drops_every_rule_it_starts() {
    let root = project();
    write(
        root.path(),
        "knar.toml",
        "[per-file-ignores]\n\"scripts/*.py\" = [\"KNR0\"]\n",
    );
    assert!(settings(root.path(), "scripts/run.py").rules.is_empty());
    assert_eq!(
        codes(&settings(root.path(), "scripts/sub/run.txt")),
        ["KNR001", "KNR002"]
    );
}

#[test]
fn a_per_file_ignore_glob_without_a_slash_matches_at_any_depth() {
    let root = project();
    write(
        root.path(),
        "knar.toml",
        "[per-file-ignores]\n\"*_pb2.py\" = [\"KNR002\"]\n",
    );
    assert_eq!(codes(&settings(root.path(), "a/b/x_pb2.py")), ["KNR001"]);
    assert_eq!(
        codes(&settings(root.path(), "a/b/x.py")),
        ["KNR001", "KNR002"]
    );
}

#[test]
fn per_file_ignores_apply_on_top_of_select_and_ignore() {
    let root = project();
    write(
        root.path(),
        "knar.toml",
        "select = [\"KNR0\"]\nignore = [\"KNR002\"]\n\n[per-file-ignores]\n\"tests/*\" = [\"KNR001\"]\n",
    );
    assert!(settings(root.path(), "tests/a.py").rules.is_empty());
    assert_eq!(codes(&settings(root.path(), "src/a.py")), ["KNR001"]);
}

#[test]
fn several_per_file_ignore_patterns_all_apply() {
    let root = project();
    write(
        root.path(),
        "knar.toml",
        "[per-file-ignores]\n\"tests/*\" = [\"KNR001\"]\n\"tests/legacy_*.py\" = [\"KNR002\"]\n",
    );
    assert!(settings(root.path(), "tests/legacy_a.py").rules.is_empty());
    assert_eq!(codes(&settings(root.path(), "tests/new_a.py")), ["KNR002"]);
}

#[test]
fn per_file_ignores_are_rooted_at_the_config_directory() {
    let root = project();
    let inner = mkdir(root.path(), "project");
    write(
        &inner,
        "knar.toml",
        "[per-file-ignores]\n\"/tests/*\" = [\"KNR001\"]\n",
    );
    assert_eq!(codes(&settings(&inner, "tests/a.py")), ["KNR002"]);
    assert_eq!(
        codes(&settings(&inner, "src/tests/a.py")),
        ["KNR001", "KNR002"]
    );
}

#[test]
fn per_file_ignores_work_in_a_pyproject() {
    let root = project();
    write(
        root.path(),
        "pyproject.toml",
        "[tool.knar.per-file-ignores]\n\"tests/*\" = [\"KNR002\"]\n",
    );
    assert_eq!(codes(&settings(root.path(), "tests/a.py")), ["KNR001"]);
}

#[test]
fn an_unknown_selector_in_per_file_ignores_is_an_error() {
    let (path, key, message, display) =
        knar_toml_error("[per-file-ignores]\n\"scripts\" = [\"NOPE\"]\n");
    assert_eq!(key, "per-file-ignores.scripts");
    assert_eq!(message, "unknown rule selector `NOPE`");
    assert_eq!(
        display,
        format!(
            "{}: `per-file-ignores.scripts`: unknown rule selector `NOPE`",
            path.display()
        )
    );
}

#[test]
fn an_unknown_selector_in_pyproject_per_file_ignores_names_the_tool_knar_key() {
    let (_, key, message, _) =
        pyproject_error("[tool.knar.per-file-ignores]\n\"scripts\" = [\"KNR001\", \"XYZ\"]\n");
    assert_eq!(key, "tool.knar.per-file-ignores.scripts");
    assert_eq!(message, "unknown rule selector `XYZ`");
}

#[test]
fn per_file_ignores_must_map_to_arrays_of_strings() {
    let (_, key, message, _) = knar_toml_error("[per-file-ignores]\n\"scripts\" = \"KNR001\"\n");
    assert_eq!(key, "per-file-ignores.scripts");
    assert_eq!(message, "expected an array of strings, found string");
}

// 7. rule options

#[test]
fn rule_options_default_to_three_branches() {
    let root = project();
    write(root.path(), "knar.toml", "select = [\"ALL\"]\n");
    let settings = settings(root.path(), "a.py");
    assert_eq!(settings.rule_options.if_chain_to_match.min_branches, 3);
    assert_eq!(
        settings.rule_options.isinstance_chain_to_match.min_branches,
        3
    );
}

#[test]
fn min_branches_two_sets_only_that_rules_option() {
    let root = project();
    write(
        root.path(),
        "knar.toml",
        "[rules.if-chain-to-match]\nmin-branches = 2\n",
    );
    let settings = settings(root.path(), "a.py");
    assert_eq!(settings.rule_options.if_chain_to_match.min_branches, 2);
    assert_eq!(
        settings.rule_options.isinstance_chain_to_match.min_branches,
        3
    );
}

#[test]
fn each_rule_reads_its_own_min_branches() {
    let root = project();
    write(
        root.path(),
        "knar.toml",
        "[rules.if-chain-to-match]\nmin-branches = 5\n\n[rules.isinstance-chain-to-match]\nmin-branches = 2\n",
    );
    let settings = settings(root.path(), "a.py");
    assert_eq!(settings.rule_options.if_chain_to_match.min_branches, 5);
    assert_eq!(
        settings.rule_options.isinstance_chain_to_match.min_branches,
        2
    );
}

#[test]
fn rule_options_in_a_pyproject_are_read() {
    let root = project();
    write(
        root.path(),
        "pyproject.toml",
        "[tool.knar.rules.isinstance-chain-to-match]\nmin-branches = 4\n",
    );
    let settings = settings(root.path(), "a.py");
    assert_eq!(
        settings.rule_options.isinstance_chain_to_match.min_branches,
        4
    );
    assert_eq!(settings.rule_options.if_chain_to_match.min_branches, 3);
}

#[test]
fn an_empty_rule_table_keeps_the_default() {
    let root = project();
    write(root.path(), "knar.toml", "[rules.if-chain-to-match]\n");
    assert_eq!(
        settings(root.path(), "a.py")
            .rule_options
            .if_chain_to_match
            .min_branches,
        3
    );
}

#[test]
fn min_branches_of_one_is_rejected() {
    let (path, key, message, display) =
        knar_toml_error("[rules.if-chain-to-match]\nmin-branches = 1\n");
    assert_eq!(key, "rules.if-chain-to-match.min-branches");
    assert_eq!(message, "must be at least 2, found 1");
    assert_eq!(
        display,
        format!(
            "{}: `rules.if-chain-to-match.min-branches`: must be at least 2, found 1",
            path.display()
        )
    );
}

#[test]
fn a_negative_min_branches_is_rejected() {
    let (_, key, message, _) =
        pyproject_error("[tool.knar.rules.isinstance-chain-to-match]\nmin-branches = -4\n");
    assert_eq!(
        key,
        "tool.knar.rules.isinstance-chain-to-match.min-branches"
    );
    assert_eq!(message, "must be at least 2, found -4");
}

#[test]
fn an_unknown_rule_name_is_an_error() {
    let (_, key, message, _) =
        pyproject_error("[tool.knar.rules.no-such-rule]\nmin-branches = 2\n");
    assert_eq!(key, "tool.knar.rules.no-such-rule");
    assert_eq!(message, "unknown rule");
}

#[test]
fn a_rule_code_is_not_a_rule_name() {
    let (_, key, message, _) = knar_toml_error("[rules.KNR001]\nmin-branches = 2\n");
    assert_eq!(key, "rules.KNR001");
    assert_eq!(message, "unknown rule");
}

#[test]
fn an_unknown_key_under_a_rule_is_an_error() {
    let (_, key, message, display) =
        pyproject_error("[tool.knar.rules.if-chain-to-match]\nmax-branches = 2\n");
    assert_eq!(key, "tool.knar.rules.if-chain-to-match.max-branches");
    assert_eq!(message, "unknown key");
    assert!(display.ends_with("`tool.knar.rules.if-chain-to-match.max-branches`: unknown key"));
}

#[test]
fn an_unknown_key_under_a_rule_in_a_knar_toml_has_a_bare_key() {
    let (_, key, message, _) =
        knar_toml_error("[rules.isinstance-chain-to-match]\nmin-branch = 2\n");
    assert_eq!(key, "rules.isinstance-chain-to-match.min-branch");
    assert_eq!(message, "unknown key");
}

// 8. Validation

#[test]
fn an_unknown_top_level_key_in_a_knar_toml_is_an_error() {
    let (path, key, message, display) = knar_toml_error("colour = true\n");
    assert_eq!(key, "colour");
    assert_eq!(message, "unknown key");
    assert_eq!(
        display,
        format!("{}: `colour`: unknown key", path.display())
    );
}

#[test]
fn an_unknown_key_in_tool_knar_is_an_error_with_the_full_key_path() {
    let (path, key, message, display) = pyproject_error("[tool.knar]\ncolour = true\n");
    assert_eq!(key, "tool.knar.colour");
    assert_eq!(message, "unknown key");
    assert_eq!(
        display,
        format!("{}: `tool.knar.colour`: unknown key", path.display())
    );
}

#[test]
fn extend_select_is_not_a_config_key() {
    let (_, key, message, _) = knar_toml_error("extend-select = [\"KNR001\"]\n");
    assert_eq!(key, "extend-select");
    assert_eq!(message, "unknown key");
}

#[test]
fn a_select_string_is_a_type_error() {
    let (path, key, message, display) = knar_toml_error("select = \"KNR001\"\n");
    assert_eq!(key, "select");
    assert_eq!(message, "expected an array of strings, found string");
    assert_eq!(
        display,
        format!(
            "{}: `select`: expected an array of strings, found string",
            path.display()
        )
    );
}

#[test]
fn a_type_error_in_a_pyproject_names_the_tool_knar_key() {
    let (path, key, _, display) = pyproject_error("[tool.knar]\nselect = \"KNR001\"\n");
    assert_eq!(key, "tool.knar.select");
    assert_eq!(
        display,
        format!(
            "{}: `tool.knar.select`: expected an array of strings, found string",
            path.display()
        )
    );
}

#[test]
fn ignore_exclude_and_extend_exclude_must_be_arrays_of_strings() {
    for key in ["ignore", "exclude", "extend-exclude"] {
        let (_, error_key, message, _) = knar_toml_error(&format!("{key} = 7\n"));
        assert_eq!(error_key, key);
        assert_eq!(
            message, "expected an array of strings, found integer",
            "{key}"
        );
    }
}

#[test]
fn rules_must_be_a_table() {
    let (_, key, message, _) = knar_toml_error("rules = 3\n");
    assert_eq!(key, "rules");
    assert_eq!(message, "expected a table, found integer");
}

#[test]
fn per_file_ignores_must_be_a_table() {
    let (_, key, message, _) = knar_toml_error("per-file-ignores = [\"a\"]\n");
    assert_eq!(key, "per-file-ignores");
    assert_eq!(message, "expected a table, found array");
}

#[test]
fn a_rule_entry_must_be_a_table() {
    let (_, key, message, _) = pyproject_error("[tool.knar.rules]\nif-chain-to-match = 3\n");
    assert_eq!(key, "tool.knar.rules.if-chain-to-match");
    assert_eq!(message, "expected a table, found integer");
}

#[test]
fn min_branches_must_be_an_integer() {
    let (_, key, message, _) = knar_toml_error("[rules.if-chain-to-match]\nmin-branches = \"2\"\n");
    assert_eq!(key, "rules.if-chain-to-match.min-branches");
    assert_eq!(message, "expected an integer, found string");
}

#[test]
fn tool_knar_must_be_a_table() {
    let (_, key, message, _) = pyproject_error("[tool]\nknar = 1\n");
    assert_eq!(key, "tool.knar");
    assert_eq!(message, "expected a table, found integer");
}

#[test]
fn an_invalid_config_is_reported_again_for_every_directory_it_governs() {
    let root = project();
    write(root.path(), "knar.toml", "select = \"KNR001\"\n");
    let a = mkdir(root.path(), "a");
    let b = mkdir(root.path(), "b");
    let resolver = Resolver::default();
    let (path_a, key_a, _) = invalid(resolve_err(&resolver, &a));
    let (path_b, key_b, _) = invalid(resolve_err(&resolver, &b));
    assert_eq!(path_a, path_b);
    assert_eq!(key_a, key_b);
}

#[test]
fn a_valid_config_selects_the_registry_rules_through_a_ruleset() {
    let root = project();
    write(root.path(), "knar.toml", "select = [\"KNR0\"]\n");
    let settings = settings(root.path(), "a.py");
    let expected: RuleSet = Rule::all().iter().copied().collect();
    assert_eq!(settings.rules.len(), expected.len());
    for rule in Rule::all() {
        assert!(settings.rules.contains(*rule));
    }
}
