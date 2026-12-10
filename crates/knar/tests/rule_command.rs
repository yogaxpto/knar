//! `knar rule <CODE|name>` and `knar rules`: the rule pages and the rule list.

use std::path::PathBuf;
use std::process::{Command, Output};

use knar_linter::{FixAvailability, Rule};
use serde_json::{Value, json};

fn knar(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_knar"))
        .args(args)
        .output()
        .expect("the knar binary runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("stdout is UTF-8")
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("stderr is UTF-8")
}

/// The contents of `docs/rules/<CODE>.md` of the repository.
fn docs_of(rule: Rule) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/rules")
        .join(format!("{}.md", rule.code().as_str()));
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("the page {} is readable: {error}", path.display()))
}

fn fix_word(rule: Rule) -> &'static str {
    match rule.fix_availability() {
        FixAvailability::None => "none",
        FixAvailability::Sometimes => "sometimes",
        FixAvailability::Always => "always",
    }
}

fn min_python(rule: Rule) -> String {
    let version = rule.min_python_version();
    format!("{}.{}", version.major, version.minor)
}

fn assert_unknown_rule(argument: &str) {
    let output = knar(&["rule", argument]);
    assert_eq!(output.status.code(), Some(2), "knar rule {argument}");
    assert_eq!(stdout(&output), "", "knar rule {argument}: stdout");
    assert_eq!(
        stderr(&output),
        format!("error: unknown rule `{argument}`\n"),
        "knar rule {argument}: stderr"
    );
}

/// Clap's own refusal: exit 2, nothing on stdout, and the message names the bad value.
fn assert_format_refused(args: &[&str], value: &str) {
    let output = knar(args);
    assert_eq!(output.status.code(), Some(2), "knar {args:?}");
    assert_eq!(stdout(&output), "", "knar {args:?}: stdout");
    let message = stderr(&output);
    assert!(
        message.contains(&format!("invalid value '{value}'")),
        "knar {args:?}: stderr was {message:?}"
    );
    assert!(
        message.contains("--output-format"),
        "knar {args:?}: stderr was {message:?}"
    );
    assert!(
        message.contains("text") && message.contains("json"),
        "knar {args:?}: stderr was {message:?}"
    );
}

// knar rule <X>: text

#[test]
fn rule_by_code_prints_the_page_verbatim() {
    for &rule in Rule::all() {
        let code = rule.code().as_str();
        let output = knar(&["rule", code]);
        assert_eq!(output.status.code(), Some(0), "knar rule {code}");
        assert_eq!(stdout(&output), docs_of(rule), "knar rule {code}: stdout");
        assert_eq!(stderr(&output), "", "knar rule {code}: stderr");
    }
}

#[test]
fn rule_by_name_prints_the_same_page_as_by_code() {
    for &rule in Rule::all() {
        let name = rule.name();
        let output = knar(&["rule", name]);
        assert_eq!(output.status.code(), Some(0), "knar rule {name}");
        assert_eq!(stdout(&output), docs_of(rule), "knar rule {name}: stdout");
        assert_eq!(stderr(&output), "", "knar rule {name}: stderr");
    }
}

#[test]
fn rule_adds_no_trailing_newline_to_the_page() {
    // The pages end with exactly one newline; the output must end the same way.
    let output = knar(&["rule", "KNR001"]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    assert!(text.ends_with('\n'), "the page ends with a newline");
    assert!(!text.ends_with("\n\n"), "no second newline was added");
    assert_eq!(text.len(), docs_of(Rule::IfChainToMatch).len());
}

#[test]
fn rule_text_is_the_default_output_format() {
    let default = knar(&["rule", "KNR001"]);
    let text = knar(&["rule", "KNR001", "--output-format", "text"]);
    assert_eq!(text.status.code(), Some(0));
    assert_eq!(stdout(&text), docs_of(Rule::IfChainToMatch));
    assert_eq!(stdout(&default), stdout(&text));
}

#[test]
fn rule_accepts_the_format_flag_before_the_argument() {
    let output = knar(&["rule", "--output-format", "text", "KNR002"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), docs_of(Rule::IsinstanceChainToMatch));
}

// knar rule <X>: unknown

#[test]
fn rule_with_an_unknown_code_exits_2_with_the_exact_error() {
    assert_unknown_rule("KNR999");
}

#[test]
fn rule_with_an_unknown_name_exits_2_with_the_exact_error() {
    assert_unknown_rule("no-such-rule");
}

#[test]
fn rule_with_a_code_prefix_exits_2_with_the_exact_error() {
    assert_unknown_rule("KNR");
    assert_unknown_rule("KNR00");
}

#[test]
fn rule_with_a_lower_case_code_or_a_wrong_case_name_is_unknown() {
    assert_unknown_rule("knr001");
    assert_unknown_rule("IF-CHAIN-TO-MATCH");
}

#[test]
fn rule_unknown_with_json_format_still_exits_2_with_the_exact_error() {
    let output = knar(&["rule", "KNR999", "--output-format", "json"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(stdout(&output), "");
    assert_eq!(stderr(&output), "error: unknown rule `KNR999`\n");
}

// knar rule <X>: json

#[test]
fn rule_json_is_one_object_with_the_rule_metadata_and_the_page() {
    for &rule in Rule::all() {
        let code = rule.code().as_str();
        let output = knar(&["rule", code, "--output-format", "json"]);
        assert_eq!(output.status.code(), Some(0), "knar rule {code} json");
        assert_eq!(stderr(&output), "", "knar rule {code} json: stderr");
        let value: Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|error| panic!("stdout is JSON ({error}): {}", stdout(&output)));
        let expected = json!({
            "code": code,
            "name": rule.name(),
            "summary": rule.summary(),
            "fix": fix_word(rule),
            "min_python": min_python(rule),
            "docs": docs_of(rule),
        });
        assert_eq!(value, expected, "knar rule {code} json");
    }
}

#[test]
fn rule_json_has_exactly_the_six_keys() {
    let output = knar(&["rule", "KNR001", "--output-format", "json"]);
    assert_eq!(output.status.code(), Some(0));
    let value: Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON");
    let object = value.as_object().expect("a JSON object");
    let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        ["code", "docs", "fix", "min_python", "name", "summary"]
    );
}

#[test]
fn rule_json_by_name_is_the_same_object_as_by_code() {
    let by_code = knar(&["rule", "KNR002", "--output-format", "json"]);
    let by_name = knar(&[
        "rule",
        "isinstance-chain-to-match",
        "--output-format",
        "json",
    ]);
    assert_eq!(by_name.status.code(), Some(0));
    assert_eq!(stdout(&by_name), stdout(&by_code));
    let value: Value = serde_json::from_slice(&by_name.stdout).expect("stdout is JSON");
    assert_eq!(value["code"], "KNR002");
    assert_eq!(value["min_python"], "3.10");
}

#[test]
fn rule_json_is_pretty_printed_and_ends_with_a_newline() {
    let output = knar(&["rule", "KNR001", "--output-format", "json"]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    assert!(text.starts_with("{\n  \""), "stdout was {text:?}");
    assert!(text.ends_with("\n}\n"), "stdout was {text:?}");
}

// knar rule: arguments

#[test]
fn rule_without_an_argument_exits_2_and_asks_for_one() {
    let output = knar(&["rule"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(stdout(&output), "");
    let message = stderr(&output);
    assert!(
        message.contains("required arguments were not provided"),
        "stderr was {message:?}"
    );
}

#[test]
fn rule_refuses_the_github_and_concise_formats() {
    assert_format_refused(&["rule", "KNR001", "--output-format", "github"], "github");
    assert_format_refused(&["rule", "KNR001", "--output-format", "concise"], "concise");
}

// knar rules: text

#[test]
fn rules_prints_one_aligned_line_per_rule_and_nothing_else() {
    let width = Rule::all()
        .iter()
        .map(|rule| rule.name().len())
        .max()
        .expect("there are rules");
    let mut expected = String::new();
    for &rule in Rule::all() {
        expected.push_str(&format!(
            "{}  {:<width$}  fix: {:<9}  python >= {}\n",
            rule.code().as_str(),
            rule.name(),
            fix_word(rule),
            min_python(rule),
        ));
    }
    let output = knar(&["rules"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), expected);
    assert_eq!(stderr(&output), "");
}

#[test]
fn rules_lists_the_known_rules_in_registry_order() {
    let output = knar(&["rules"]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    let codes: Vec<&str> = text
        .lines()
        .map(|line| line.split_whitespace().next().expect("a code"))
        .collect();
    let expected: Vec<&str> = Rule::all()
        .iter()
        .map(|rule| rule.code().as_str())
        .collect();
    assert_eq!(codes, expected);
    assert_eq!(
        text.lines().next(),
        Some("KNR001  if-chain-to-match          fix: sometimes  python >= 3.8")
    );
}

#[test]
fn rules_text_is_the_default_output_format() {
    let default = knar(&["rules"]);
    let text = knar(&["rules", "--output-format", "text"]);
    assert_eq!(text.status.code(), Some(0));
    assert_eq!(stdout(&text), stdout(&default));
    assert!(!stdout(&text).is_empty());
}

// knar rules: json

#[test]
fn rules_json_is_an_array_with_one_object_per_rule_without_docs() {
    let output = knar(&["rules", "--output-format", "json"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");
    let value: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("stdout is JSON ({error}): {}", stdout(&output)));
    let expected: Vec<Value> = Rule::all()
        .iter()
        .map(|&rule| {
            json!({
                "code": rule.code().as_str(),
                "name": rule.name(),
                "summary": rule.summary(),
                "fix": fix_word(rule),
                "min_python": min_python(rule),
            })
        })
        .collect();
    assert_eq!(value, Value::Array(expected));
}

#[test]
fn rules_json_objects_have_exactly_the_five_keys() {
    let output = knar(&["rules", "--output-format", "json"]);
    assert_eq!(output.status.code(), Some(0));
    let value: Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON");
    let items = value.as_array().expect("a JSON array");
    assert_eq!(items.len(), Rule::all().len());
    for item in items {
        let mut keys: Vec<&str> = item
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["code", "fix", "min_python", "name", "summary"]);
    }
}

#[test]
fn rules_json_is_pretty_printed_and_ends_with_a_newline() {
    let output = knar(&["rules", "--output-format", "json"]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    assert!(text.starts_with("[\n  {\n"), "stdout was {text:?}");
    assert!(text.ends_with("\n  }\n]\n"), "stdout was {text:?}");
}

// knar rules: arguments

#[test]
fn rules_refuses_the_github_and_concise_formats() {
    assert_format_refused(&["rules", "--output-format", "github"], "github");
    assert_format_refused(&["rules", "--output-format", "concise"], "concise");
}
