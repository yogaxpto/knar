//! `knar check --output-format`: the same run in every format, and the GitHub escaping.
//!
//! One run covers a finding with no fix, a safe fix, an unsafe fix and a syntax error. The cases
//! come from `resources/test/fixtures/KNR002.py`. The files are checked by relative path from
//! their own directory, so the paths in the reports are the same on every machine.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

/// `comment_in_the_if_header`: reported, no fix (the comment cannot be carried over).
const NO_FIX: &str = r#"def comment_in_the_if_header(value):
    if (isinstance(value, int)  # int
            or isinstance(value, float)):
        return "number"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, bytes):
        return "bytes"
"#;

/// `one_class_per_arm`: reported, safe fix.
const SAFE_FIX: &str = r#"def one_class_per_arm(value):
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, float):
        return "float"
"#;

/// `module_constant_tuple`: reported, unsafe fix (the name may not be a class).
const UNSAFE_FIX: &str = r#"NUMBERS = (int, float)


def module_constant_tuple(value):
    if isinstance(value, NUMBERS):
        return "number"
    elif isinstance(value, str):
        return "str"
    else:
        return "other"
"#;

/// One syntax error, on line 3.
const SYNTAX_ERROR: &str = "x = 1\ny = 2\nif x ==:\n    pass\n";

/// Valid source with nothing to report.
const CLEAN: &str = "x = 1\nprint(x)\n";

/// The four files, in the order `knar` reports them (sorted by path).
const FILES: [&str; 4] = ["nofix.py", "safe.py", "syntax.py", "unsafe.py"];

fn write(dir: &Path, name: &str, content: &str) {
    fs::write(dir.join(name), content).expect("the file is written");
}

/// A temporary directory holding the four files.
fn project() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "nofix.py", NO_FIX);
    write(tmp.path(), "safe.py", SAFE_FIX);
    write(tmp.path(), "syntax.py", SYNTAX_ERROR);
    write(tmp.path(), "unsafe.py", UNSAFE_FIX);
    tmp
}

/// Runs `knar check <args>` with `dir` as the working directory.
fn check_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_knar"))
        .arg("check")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("the knar binary runs")
}

/// Runs the four files in `format`, plus `extra` flags, and returns the exit code and stdout.
fn run(format: &str, extra: &[&str]) -> (Option<i32>, String) {
    let tmp = project();
    let mut args = vec!["--output-format", format];
    args.extend_from_slice(extra);
    args.extend_from_slice(&FILES);
    let output = check_in(tmp.path(), &args);
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

#[test]
fn the_cases_have_the_fix_kind_they_claim() {
    let (code, json) = run("json", &[]);
    assert_eq!(code, Some(1));
    let items: Vec<Value> = serde_json::from_str(&json).expect("stdout is valid JSON");
    let kinds: Vec<(&str, Option<&str>, Option<&str>)> = items
        .iter()
        .map(|item| {
            (
                item["filename"].as_str().expect("a filename"),
                item["code"].as_str(),
                item["fix"]["applicability"].as_str(),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("nofix.py", Some("KNR002"), None),
            ("safe.py", Some("KNR002"), Some("safe")),
            ("syntax.py", None, None),
            ("unsafe.py", Some("KNR002"), Some("unsafe")),
        ]
    );
}

#[test]
fn text_report_of_every_kind_of_finding() {
    let (code, stdout) = run("text", &[]);
    assert_eq!(code, Some(1));
    insta::assert_snapshot!(stdout, @"
    nofix.py:2:5: KNR002 Convert `isinstance` chain on `value` to `match`
    safe.py:2:5: KNR002 [*] Convert `isinstance` chain on `value` to `match`
    syntax.py:3:8: SyntaxError: Expected an expression
    unsafe.py:5:5: KNR002 Convert `isinstance` chain on `value` to `match`
    Found 4 errors.
    [*] 1 fixable with the `--fix` option (1 hidden fix can be enabled with the `--unsafe-fixes` option).
    ");
}

#[test]
fn json_report_of_every_kind_of_finding() {
    let (code, stdout) = run("json", &[]);
    assert_eq!(code, Some(1));
    insta::assert_snapshot!(stdout, @r#"
    [
      {
        "code": "KNR002",
        "message": "Convert `isinstance` chain on `value` to `match`",
        "filename": "nofix.py",
        "location": {
          "row": 2,
          "column": 5
        },
        "end_location": {
          "row": 3,
          "column": 42
        },
        "fix": null
      },
      {
        "code": "KNR002",
        "message": "Convert `isinstance` chain on `value` to `match`",
        "filename": "safe.py",
        "location": {
          "row": 2,
          "column": 5
        },
        "end_location": {
          "row": 2,
          "column": 31
        },
        "fix": {
          "applicability": "safe",
          "message": "Convert to `match`",
          "edits": [
            {
              "content": "match value:\n        case int():\n            return \"int\"\n        case str():\n            return \"str\"\n        case float():\n            return \"float\"",
              "location": {
                "row": 2,
                "column": 5
              },
              "end_location": {
                "row": 7,
                "column": 23
              }
            }
          ]
        }
      },
      {
        "code": null,
        "message": "Expected an expression",
        "filename": "syntax.py",
        "location": {
          "row": 3,
          "column": 8
        },
        "end_location": {
          "row": 3,
          "column": 9
        },
        "fix": null
      },
      {
        "code": "KNR002",
        "message": "Convert `isinstance` chain on `value` to `match`",
        "filename": "unsafe.py",
        "location": {
          "row": 5,
          "column": 5
        },
        "end_location": {
          "row": 5,
          "column": 35
        },
        "fix": {
          "applicability": "unsafe",
          "message": "Convert to `match`",
          "edits": [
            {
              "content": "match value:\n        case NUMBERS():\n            return \"number\"\n        case str():\n            return \"str\"\n        case _:\n            return \"other\"",
              "location": {
                "row": 5,
                "column": 5
              },
              "end_location": {
                "row": 10,
                "column": 23
              }
            }
          ]
        }
      }
    ]
    "#);
}

#[test]
fn github_report_of_every_kind_of_finding() {
    let (code, stdout) = run("github", &[]);
    assert_eq!(code, Some(1));
    insta::assert_snapshot!(stdout, @r"
    ::error title=knar (KNR002),file=nofix.py,line=2,col=5,endLine=3,endColumn=42::nofix.py:2:5: KNR002 Convert `isinstance` chain on `value` to `match`
    ::error title=knar (KNR002),file=safe.py,line=2,col=5,endLine=2,endColumn=31::safe.py:2:5: KNR002 Convert `isinstance` chain on `value` to `match`
    ::error title=knar (syntax error),file=syntax.py,line=3,col=8,endLine=3,endColumn=9::syntax.py:3:8: SyntaxError: Expected an expression
    ::error title=knar (KNR002),file=unsafe.py,line=5,col=5,endLine=5,endColumn=35::unsafe.py:5:5: KNR002 Convert `isinstance` chain on `value` to `match`
    ");
}

#[test]
fn concise_report_of_every_kind_of_finding() {
    let (code, stdout) = run("concise", &[]);
    assert_eq!(code, Some(1));
    insta::assert_snapshot!(stdout, @r"
    nofix.py:2:5: KNR002 Convert `isinstance` chain on `value` to `match`
    safe.py:2:5: KNR002 [*] Convert `isinstance` chain on `value` to `match`
    syntax.py:3:8: SyntaxError: Expected an expression
    unsafe.py:5:5: KNR002 Convert `isinstance` chain on `value` to `match`
    Found 4 errors.
    [*] 1 fixable with the `--fix` option (1 hidden fix can be enabled with the `--unsafe-fixes` option).
    ");
}

#[test]
fn concise_marks_the_unsafe_fix_with_unsafe_fixes() {
    let (code, stdout) = run("concise", &["--unsafe-fixes"]);
    assert_eq!(code, Some(1));
    insta::assert_snapshot!(stdout, @r"
    nofix.py:2:5: KNR002 Convert `isinstance` chain on `value` to `match`
    safe.py:2:5: KNR002 [*] Convert `isinstance` chain on `value` to `match`
    syntax.py:3:8: SyntaxError: Expected an expression
    unsafe.py:5:5: KNR002 [*] Convert `isinstance` chain on `value` to `match`
    Found 4 errors.
    [*] 2 fixable with the `--fix` option.
    ");
}

#[test]
fn concise_of_a_clean_tree_says_all_checks_passed() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CLEAN);
    let output = check_in(tmp.path(), &["--output-format", "concise", "a.py"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "All checks passed!\n"
    );
}

#[test]
fn github_prints_nothing_and_exits_0_without_findings() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a.py", CLEAN);
    let output = check_in(tmp.path(), &["--output-format", "github", "a.py"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
}

#[test]
fn github_escapes_percent_comma_and_colon_in_a_file_name() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a%b,c:d.py", SAFE_FIX);
    let output = check_in(tmp.path(), &["--output-format", "github", "a%b,c:d.py"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "::error title=knar (KNR002),file=a%25b%2Cc%3Ad.py,line=2,col=5,endLine=2,endColumn=31\
         ::a%25b,c:d.py:2:5: KNR002 Convert `isinstance` chain on `value` to `match`\n"
    );
}

#[test]
fn github_escapes_a_newline_in_a_file_name() {
    let tmp = tempfile::tempdir().expect("a temporary directory is created");
    write(tmp.path(), "a\nb.py", SAFE_FIX);
    let output = check_in(tmp.path(), &["--output-format", "github", "a\nb.py"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "::error title=knar (KNR002),file=a%0Ab.py,line=2,col=5,endLine=2,endColumn=31\
         ::a%0Ab.py:2:5: KNR002 Convert `isinstance` chain on `value` to `match`\n"
    );
}
