//! The guards over the KNR001 fixture: the fixed output re-parses, a second fix changes
//! nothing, and the fix keeps what it must keep.

use std::path::Path;

use knar_diagnostics::Applicability;
use knar_linter::{FixResult, LinterSettings, fix_source};
use knar_python::parser::parse_module;

const FIXTURE: &str = include_str!("../../../resources/test/fixtures/KNR001.py");

/// The "after" text of the guide's example (§6), as it stands at column 0.
const GUIDE_AFTER: &str = "\
match status:
    case 200:
        handle_ok()
    case 404 | 410:
        handle_missing()
    case 500 | 502 | 503:
        retry()
    case _:
        fail(status)
";

fn fix(source: &str) -> FixResult {
    fix_source(
        Path::new("KNR001.py"),
        source,
        &LinterSettings::default(),
        false,
    )
}

fn top_level_def_names(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter_map(|line| line.strip_prefix("def "))
        .filter_map(|rest| rest.split('(').next())
        .collect()
}

#[test]
fn the_fixture_parses() {
    assert!(parse_module(FIXTURE).is_ok());
}

#[test]
fn the_fixed_fixture_parses() {
    let result = fix(FIXTURE);

    assert_eq!(result.introduced_syntax_error, None);
    if let Err(error) = parse_module(&result.source) {
        panic!("the fixed fixture does not parse: {error}");
    }
}

#[test]
fn fixing_the_fixed_fixture_changes_nothing() {
    let first = fix(FIXTURE);
    assert!(first.fixed > 0);

    let second = fix(&first.source);

    assert_eq!(second.fixed, 0);
    assert_eq!(second.source, first.source);
    assert_eq!(second.introduced_syntax_error, None);
}

#[test]
fn the_fixed_fixture_contains_the_example_of_the_guide_indented_once() {
    let result = fix(FIXTURE);
    let indented: String = GUIDE_AFTER
        .lines()
        .map(|line| format!("    {line}\n"))
        .collect();

    assert!(result.fixed > 0);
    assert!(
        result.source.contains(&indented),
        "the guide's `match` is missing from the fixed fixture"
    );
}

#[test]
fn every_top_level_function_is_still_there_in_the_same_order() {
    let result = fix(FIXTURE);

    let before = top_level_def_names(FIXTURE);
    assert!(!before.is_empty());
    assert_eq!(top_level_def_names(&result.source), before);
}

#[test]
fn no_diagnostic_of_the_fixed_fixture_has_a_safe_fix() {
    let result = fix(FIXTURE);

    let safe: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|diagnostic| {
            diagnostic
                .fix
                .iter()
                .any(|fix| fix.applicability() == Applicability::Safe)
        })
        .collect();
    assert!(safe.is_empty(), "safe fixes left: {safe:?}");
}

#[test]
fn the_fixed_fixture_matches_its_snapshot() {
    let result = fix(FIXTURE);

    insta::assert_snapshot!("knr001_fixture_fixed", result.source);
}

#[test]
fn a_fixture_with_crlf_line_endings_is_fixed_to_crlf_only() {
    let crlf = FIXTURE.replace('\n', "\r\n");

    let result = fix(&crlf);

    assert!(result.fixed > 0);
    assert_eq!(result.introduced_syntax_error, None);
    assert!(
        !result.source.replace("\r\n", "").contains('\n'),
        "a bare line feed is left in the fixed output"
    );
    assert!(result.source.contains("match status:\r\n"));
    if let Err(error) = parse_module(&result.source) {
        panic!("the fixed CRLF fixture does not parse: {error}");
    }
}
