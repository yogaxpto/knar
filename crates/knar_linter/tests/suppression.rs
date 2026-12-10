//! Black-box tests of suppression comments through `lint_source` and `fix_source`.
//!
//! A suppression test renders a template with a directive in the place of `MARK`. Every
//! directive of a table is one case; the failing cases are listed together in the message.
//! The `*_control` tests render the same templates with a plain comment or another tool's code
//! and expect the finding, so a suppression test cannot pass for the wrong reason.

use std::path::Path;

use knar_linter::{LinterSettings, fix_source, lint_source};

const MARK: &str = "@@";

/// Comments that suppress nothing of knar's: the controls of every suppression case.
const CONTROLS: &[&str] = &[
    "# a comment",
    "# noqa: E501",
    "# knar: ignore[E501]",
    "# knar: noqa: E501",
];

/// A three-arm KNR001 chain on `subject`, with `if_suffix` after the colon of its `if` line.
fn knr001_chain(subject: &str, if_suffix: &str) -> String {
    format!(
        "if {subject} == 1:{if_suffix}\n    a()\nelif {subject} == 2:\n    b()\nelse:\n    c()\n"
    )
}

/// A three-arm KNR002 chain on `subject`, with `if_suffix` after the colon of its `if` line.
fn knr002_chain(subject: &str, if_suffix: &str) -> String {
    format!(
        "if isinstance({subject}, int):{if_suffix}\n    a()\n\
         elif isinstance({subject}, str):\n    b()\n\
         elif isinstance({subject}, float):\n    c()\n"
    )
}

/// The `if` line of a KNR001 chain carries the mark.
fn on_if_line() -> String {
    knr001_chain("x", &format!("  {MARK}"))
}

/// The codes of the diagnostics of `source`, in order; a syntax error is `"syntax-error"`.
fn codes(source: &str) -> Vec<&'static str> {
    lint_source(Path::new("example.py"), source, &LinterSettings::default())
        .iter()
        .map(|diagnostic| {
            diagnostic
                .kind
                .code()
                .map_or("syntax-error", |c| c.as_str())
        })
        .collect()
}

/// Renders `template` with each directive and compares the codes found with `expected`.
fn assert_codes(template: &str, directives: &[&str], expected: &[&str]) {
    let bad: Vec<String> = directives
        .iter()
        .filter_map(|directive| {
            let source = template.replace(MARK, directive);
            let found = codes(&source);
            (found != expected).then(|| format!("{directive:?} gave {found:?}"))
        })
        .collect();
    assert!(
        bad.is_empty(),
        "expected {expected:?} for every directive in\n{template}\nbut:\n{}",
        bad.join("\n")
    );
}

fn fixed(source: &str, unsafe_fixes: bool) -> String {
    fix_source(
        Path::new("example.py"),
        source,
        &LinterSettings::default(),
        unsafe_fixes,
    )
    .source
}

// ---- check 1: `# noqa: KNR001` on the `if` line ----

#[test]
fn noqa_with_the_code_on_the_if_line_removes_the_diagnostic() {
    assert_codes(&on_if_line(), &["# noqa: KNR001"], &[]);
}

#[test]
fn noqa_check_1_control_a_plain_comment_or_another_code_keeps_the_diagnostic() {
    assert_codes(&on_if_line(), CONTROLS, &["KNR001"]);
}

#[test]
fn fix_source_leaves_a_suppressed_chain_unchanged() {
    let source = on_if_line().replace(MARK, "# noqa: KNR001");
    for unsafe_fixes in [false, true] {
        assert_eq!(
            fixed(&source, unsafe_fixes),
            source,
            "unsafe_fixes = {unsafe_fixes}"
        );
    }
}

#[test]
fn fix_source_control_rewrites_the_chain_with_a_plain_comment() {
    for control in ["# a comment", "# noqa: E501"] {
        let source = on_if_line().replace(MARK, control);
        let result = fixed(&source, true);
        assert_ne!(result, source, "{control}");
        assert!(result.contains("match x:"), "{control}: {result}");
    }
}

fn two_chains(first_suffix: &str) -> String {
    format!(
        "{}\n{}",
        knr001_chain("x", &format!("  {first_suffix}")),
        knr001_chain("y", "")
    )
}

#[test]
fn only_the_unsuppressed_chain_of_two_is_reported() {
    let source = two_chains("# noqa: KNR001");
    let diagnostics = lint_source(Path::new("example.py"), &source, &LinterSettings::default());
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    let second_chain = source.find("if y").expect("the second chain");
    assert_eq!(usize::from(diagnostics[0].range.start()), second_chain);
}

#[test]
fn only_the_unsuppressed_chain_of_two_is_fixed() {
    let source = two_chains("# noqa: KNR001");
    for unsafe_fixes in [false, true] {
        let result = fixed(&source, unsafe_fixes);
        assert!(
            result.contains("if x == 1:  # noqa: KNR001\n    a()\nelif x == 2:"),
            "unsafe_fixes = {unsafe_fixes}: the suppressed chain changed:\n{result}"
        );
        assert!(
            !result.contains("match x:"),
            "unsafe_fixes = {unsafe_fixes}:\n{result}"
        );
    }
    let result = fixed(&source, true);
    assert!(result.contains("match y:"), "{result}");
}

#[test]
fn two_chains_control_both_are_reported_and_fixed() {
    let source = two_chains("# a comment");
    assert_eq!(codes(&source), ["KNR001", "KNR001"]);
    let result = fixed(&source, true);
    assert!(
        result.contains("match x:") && result.contains("match y:"),
        "{result}"
    );
}

// ---- check 2: the forms of the codes list ----

#[test]
fn noqa_codes_forms_suppress_knr001() {
    assert_codes(
        &on_if_line(),
        &[
            "# noqa: KNR001",
            "# noqa:KNR001",
            "# noqa:   KNR001",
            "# noqa : KNR001",
            "#noqa: KNR001",
            "#   noqa: KNR001",
            "# noqa: KNR001, KNR002",
            "# noqa: KNR002, KNR001",
            "# noqa: KNR001,KNR002",
            "# noqa:KNR001,KNR002",
            "# noqa: KNR001 KNR002",
            "# noqa: KNR002  KNR001",
            "# noqa: KNR001 , KNR002",
        ],
        &[],
    );
}

#[test]
fn noqa_in_any_case_suppresses_knr001() {
    assert_codes(
        &on_if_line(),
        &[
            "# NOQA: KNR001",
            "# NoQa: KNR001",
            "# nOqA:KNR001",
            "# noQA: KNR001, KNR002",
        ],
        &[],
    );
}

#[test]
fn noqa_after_other_comment_text_suppresses_knr001() {
    assert_codes(
        &on_if_line(),
        &[
            "# type: ignore  # noqa: KNR001",
            "# type: ignore # noqa:KNR001",
            "# some note # noqa: KNR001",
            "# fmt: skip # NOQA: KNR001, KNR002",
        ],
        &[],
    );
}

#[test]
fn noqa_with_other_tools_codes_mixed_in_suppresses_knr001() {
    assert_codes(
        &on_if_line(),
        &[
            "# noqa: E501, KNR001",
            "# noqa: KNR001, E501",
            "# noqa: E501 KNR001 W291",
            "# noqa:E501,KNR001",
            "# noqa: RUF100, SIM116, KNR001",
        ],
        &[],
    );
}

#[test]
fn noqa_with_a_trailing_explanation_after_the_codes_suppresses_knr001() {
    assert_codes(
        &on_if_line(),
        &[
            "# noqa: KNR001 the chain is on purpose",
            "# noqa: KNR001, KNR002 reason here",
            "# noqa: KNR001 because",
            "# noqa: KNR001 # and a second comment",
        ],
        &[],
    );
}

#[test]
fn noqa_that_names_no_knar_code_or_is_malformed_keeps_the_diagnostic() {
    assert_codes(
        &on_if_line(),
        &[
            "# noqa: E501",
            "# noqa: E501, W291",
            "# noqa: KNR",
            "# noqa: KNR0",
            "# noqa: KNR00",
            "# noqa: KNR0011",
            "# noqa: KNR999",
            "# noqa: knr001",
            "# noqa: Knr001",
            "# noqa:",
            "# noqa: ",
            "# noqaX",
            "# noqa-foo",
            "# noqa_KNR001",
            "# no qa: KNR001",
            "# KNR001",
        ],
        &["KNR001"],
    );
}

// ---- check 3: bare `# noqa` ----

const BARE_NOQA: &[&str] = &[
    "# noqa",
    "# NOQA",
    "# NoQa",
    "#noqa",
    "#   noqa",
    "# noqa  ",
    "# noqa because the chain is on purpose",
    "# noqa  because",
    "# noqa # and more",
    "# type: ignore  # noqa",
    "# some note # noqa because",
];

#[test]
fn bare_noqa_suppresses_knr001_on_that_line() {
    assert_codes(&on_if_line(), BARE_NOQA, &[]);
}

#[test]
fn bare_noqa_suppresses_knr002_on_that_line() {
    assert_codes(&knr002_chain("v", &format!("  {MARK}")), BARE_NOQA, &[]);
}

#[test]
fn bare_noqa_check_3_control_a_plain_comment_keeps_both_rules() {
    assert_codes(&on_if_line(), CONTROLS, &["KNR001"]);
    assert_codes(
        &knr002_chain("v", &format!("  {MARK}")),
        CONTROLS,
        &["KNR002"],
    );
}

#[test]
fn bare_noqa_only_suppresses_the_chain_on_its_own_line() {
    let source = format!(
        "{}\n{}",
        knr001_chain("x", "  # noqa"),
        knr002_chain("v", "")
    );
    assert_eq!(codes(&source), ["KNR002"]);
}

// ---- check 4: where a line-level directive does not count ----

const LINE_LEVEL_DIRECTIVES: &[&str] = &["# noqa: KNR001", "# noqa", "# knar: ignore[KNR001]"];

#[test]
fn a_directive_on_the_elif_line_does_not_suppress_the_chain() {
    let source = format!("if x == 1:\n    a()\nelif x == 2:  {MARK}\n    b()\nelse:\n    c()\n");
    assert_codes(&source, LINE_LEVEL_DIRECTIVES, &["KNR001"]);
}

#[test]
fn a_directive_on_the_else_line_does_not_suppress_the_chain() {
    let source = format!("if x == 1:\n    a()\nelif x == 2:\n    b()\nelse:  {MARK}\n    c()\n");
    assert_codes(&source, LINE_LEVEL_DIRECTIVES, &["KNR001"]);
}

#[test]
fn a_directive_on_the_last_line_of_the_chain_does_not_suppress_it() {
    let source = format!("if x == 1:\n    a()\nelif x == 2:\n    b()\nelse:\n    c()  {MARK}\n");
    assert_codes(&source, LINE_LEVEL_DIRECTIVES, &["KNR001"]);
}

#[test]
fn a_directive_on_the_comment_only_line_above_the_if_does_not_suppress_the_chain() {
    let source = format!("{MARK}\n{}", knr001_chain("x", ""));
    assert_codes(&source, LINE_LEVEL_DIRECTIVES, &["KNR001"]);
}

#[test]
fn a_directive_on_the_line_below_the_if_does_not_suppress_the_chain() {
    let source =
        format!("if x == 1:\n    {MARK}\n    a()\nelif x == 2:\n    b()\nelse:\n    c()\n");
    assert_codes(&source, LINE_LEVEL_DIRECTIVES, &["KNR001"]);
}

#[test]
fn a_directive_off_the_if_line_check_4_control_the_same_places_with_a_plain_comment() {
    let elif = "if x == 1:\n    a()\nelif x == 2:  @@\n    b()\nelse:\n    c()\n";
    let else_ = "if x == 1:\n    a()\nelif x == 2:\n    b()\nelse:  @@\n    c()\n";
    let above = format!("@@\n{}", knr001_chain("x", ""));
    for template in [elif.to_owned(), else_.to_owned(), above] {
        assert_codes(&template, CONTROLS, &["KNR001"]);
    }
}

#[test]
fn noqa_text_inside_a_string_on_the_if_line_does_not_suppress_the_chain() {
    for literal in [
        "\"# noqa: KNR001\"",
        "\"# noqa\"",
        "'# knar: ignore[KNR001]'",
        "\"x  # noqa: KNR001\"",
    ] {
        let source =
            format!("if x == {literal}:\n    a()\nelif x == 2:\n    b()\nelse:\n    c()\n");
        assert_eq!(codes(&source), ["KNR001"], "{literal}");
    }
}

#[test]
fn noqa_text_in_a_string_with_a_real_comment_after_it_still_counts_the_comment() {
    let source = "if x == \"# noqa: E501\":  # noqa: KNR001\n    a()\nelif x == 2:\n    b()\nelse:\n    c()\n";
    assert_eq!(codes(source), Vec::<&str>::new());
}

fn nested(outer_suffix: &str, inner_suffix: &str) -> String {
    format!(
        "if x == 1:{outer_suffix}\n\
         \x20   if y == 1:{inner_suffix}\n\
         \x20       a()\n\
         \x20   elif y == 2:\n\
         \x20       b()\n\
         \x20   else:\n\
         \x20       c()\n\
         elif x == 2:\n    d()\nelse:\n    e()\n"
    )
}

#[test]
fn a_nested_chain_with_its_own_noqa_is_suppressed_and_the_outer_one_is_reported() {
    let source = nested("", "  # noqa: KNR001");
    let diagnostics = lint_source(Path::new("example.py"), &source, &LinterSettings::default());
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(usize::from(diagnostics[0].range.start()), 0);
}

#[test]
fn an_outer_chain_with_its_own_noqa_is_suppressed_and_the_nested_one_is_reported() {
    let source = nested("  # noqa: KNR001", "");
    let diagnostics = lint_source(Path::new("example.py"), &source, &LinterSettings::default());
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(
        usize::from(diagnostics[0].range.start()),
        source.find("if y").expect("the second chain")
    );
}

#[test]
fn nested_chains_control_both_are_reported_without_a_directive() {
    assert_eq!(
        codes(&nested("  # a comment", "  # noqa: E501")),
        ["KNR001", "KNR001"]
    );
}

// ---- check 5: `# knar: ignore[...]` ----

#[test]
fn knar_ignore_with_codes_suppresses_knr001() {
    assert_codes(
        &on_if_line(),
        &[
            "# knar: ignore[KNR001]",
            "# knar: ignore[KNR001, KNR002]",
            "# knar: ignore[KNR001,KNR002]",
            "# knar: ignore[KNR002, KNR001]",
            "# knar: ignore[KNR002,KNR001]",
            "# knar: ignore[KNR001 ,KNR002]",
            "# knar: ignore[E501, KNR001]",
            "# knar: ignore[KNR001, E501]",
            "# knar: ignore[E501,KNR001,W291]",
        ],
        &[],
    );
}

#[test]
fn knar_ignore_in_any_case_and_spacing_suppresses_knr001() {
    assert_codes(
        &on_if_line(),
        &[
            "# KNAR: IGNORE[KNR001]",
            "# Knar: Ignore[KNR001]",
            "# kNaR: iGnOrE[KNR001]",
            "#knar:ignore[KNR001]",
            "#   knar:   ignore[KNR001]",
            "# knar : ignore[KNR001]",
            "# knar: ignore [KNR001]",
            "# knar : ignore [KNR001]",
        ],
        &[],
    );
}

#[test]
fn knar_ignore_after_other_comment_text_suppresses_knr001() {
    assert_codes(
        &on_if_line(),
        &[
            "# type: ignore  # knar: ignore[KNR001]",
            "# some note # knar: ignore[KNR001, KNR002]",
        ],
        &[],
    );
}

#[test]
fn knar_ignore_suppresses_knr002_by_its_code() {
    assert_codes(
        &knr002_chain("v", &format!("  {MARK}")),
        &["# knar: ignore[KNR002]", "# knar: ignore[KNR001, KNR002]"],
        &[],
    );
}

#[test]
fn knar_ignore_that_is_malformed_or_names_another_rule_keeps_the_diagnostic() {
    assert_codes(
        &on_if_line(),
        &[
            "# knar: ignore",
            "# knar: ignore KNR001",
            "# knar: ignore[]",
            "# knar: ignore[ ]",
            "# knar: ignore[KNR001",
            "# knar: ignore[KNR001, KNR002",
            "# knar: ignore(KNR001)",
            "# knar: ignore[KNR002]",
            "# knar: ignore[E501]",
            "# knar: ignore[KNR]",
            "# knar: ignore[KNR0]",
            "# knar: ignore[knr001]",
            "# knar ignore[KNR001]",
            "# knar: ignored[KNR001]",
            "# knar: noignore[KNR001]",
        ],
        &["KNR001"],
    );
}

#[test]
fn knar_ignore_for_knr001_leaves_a_knr002_chain_on_that_line_reported() {
    assert_codes(
        &knr002_chain("v", &format!("  {MARK}")),
        &["# knar: ignore[KNR001]"],
        &["KNR002"],
    );
}

#[test]
fn knar_ignore_check_5_control_a_plain_comment_or_another_code_keeps_the_diagnostic() {
    assert_codes(&on_if_line(), CONTROLS, &["KNR001"]);
}

// ---- check 6: file-level `# knar: noqa` ----

fn both_chains(between: &str) -> String {
    format!(
        "{}{between}{}",
        knr001_chain("x", ""),
        knr002_chain("v", "")
    )
}

const FILE_LEVEL_BARE: &[&str] = &[
    "# knar: noqa",
    "# KNAR: NOQA",
    "# Knar: NoQa",
    "#knar:noqa",
    "#   knar:   noqa",
    "# knar : noqa",
    "# knar: noqa because the generated file is on purpose",
    "# knar: noqa  ",
    "    # knar: noqa",
];

#[test]
fn file_level_noqa_on_the_first_line_suppresses_every_rule() {
    let source = format!("{MARK}\n{}", both_chains(""));
    assert_codes(&source, FILE_LEVEL_BARE, &[]);
}

#[test]
fn file_level_noqa_between_chains_suppresses_every_rule() {
    let source = both_chains(&format!("{MARK}\n"));
    assert_codes(&source, FILE_LEVEL_BARE, &[]);
}

#[test]
fn file_level_noqa_after_the_chain_suppresses_every_rule() {
    let source = format!("{}{MARK}\n", both_chains(""));
    assert_codes(&source, FILE_LEVEL_BARE, &[]);
}

#[test]
fn file_level_noqa_on_the_last_line_without_a_newline_suppresses_every_rule() {
    let source = format!("{}{MARK}", both_chains(""));
    assert_codes(&source, FILE_LEVEL_BARE, &[]);
}

#[test]
fn file_level_noqa_inside_a_function_or_class_body_suppresses_every_rule() {
    let source = format!("def f():\n    {MARK}\n    return 1\n\n{}", both_chains(""));
    assert_codes(&source, &["# knar: noqa"], &[]);
}

#[test]
fn file_level_noqa_stops_fix_source_from_fixing_anything() {
    let source = format!("# knar: noqa\n{}", both_chains(""));
    for unsafe_fixes in [false, true] {
        assert_eq!(
            fixed(&source, unsafe_fixes),
            source,
            "unsafe_fixes = {unsafe_fixes}"
        );
    }
}

#[test]
fn file_level_noqa_with_codes_suppresses_only_those_rules() {
    let source = format!("{MARK}\n{}", both_chains(""));
    assert_codes(
        &source,
        &[
            "# knar: noqa: KNR001",
            "# knar: noqa:KNR001",
            "# knar:noqa:KNR001",
            "# knar : noqa : KNR001",
            "# KNAR: NOQA: KNR001",
            "# knar: noqa: E501, KNR001",
            "# knar: noqa: KNR001 because of the generated code",
        ],
        &["KNR002"],
    );
    assert_codes(&source, &["# knar: noqa: KNR002"], &["KNR001"]);
    assert_codes(
        &source,
        &[
            "# knar: noqa: KNR001, KNR002",
            "# knar: noqa: KNR002 KNR001",
        ],
        &[],
    );
}

#[test]
fn file_level_noqa_with_codes_does_not_fix_the_suppressed_rule() {
    let source = format!("# knar: noqa: KNR001\n{}", both_chains(""));
    let result = fixed(&source, true);
    assert!(
        result.contains("if x == 1:\n    a()\nelif x == 2:"),
        "the KNR001 chain changed:\n{result}"
    );
}

#[test]
fn file_level_noqa_that_is_not_on_a_line_of_its_own_or_is_malformed_suppresses_nothing() {
    let trailing_code = format!("{}x = 1  {MARK}\n", both_chains(""));
    assert_codes(&trailing_code, &["# knar: noqa"], &["KNR001", "KNR002"]);

    let on_if_line = both_chains("").replacen("if x == 1:", &format!("if x == 1:  {MARK}"), 1);
    assert_codes(&on_if_line, &["# knar: noqa"], &["KNR001", "KNR002"]);

    let own_line = format!("{MARK}\n{}", both_chains(""));
    assert_codes(
        &own_line,
        &[
            "# knar: noqa:",
            "# knar: noqa: ",
            "# knar: noqax",
            "# knar: noqa-foo",
            "# knar: noqa: E501",
            "# knar: noqa: KNR",
            "# knar: noqa: knr001",
            "# knar noqa",
            "# note: knar: noqa",
            "# note # knar: noqa",
        ],
        &["KNR001", "KNR002"],
    );
}

#[test]
fn file_level_noqa_inside_a_string_suppresses_nothing() {
    let docstring = format!("\"\"\"\n{MARK}\n\"\"\"\n{}", both_chains(""));
    assert_codes(&docstring, &["# knar: noqa"], &["KNR001", "KNR002"]);

    let expression = format!("\"{MARK}\"\n{}", both_chains(""));
    assert_codes(&expression, &["# knar: noqa"], &["KNR001", "KNR002"]);
}

#[test]
fn file_level_noqa_check_6_control_a_plain_comment_keeps_every_finding() {
    let first = format!("{MARK}\n{}", both_chains(""));
    let between = both_chains(&format!("{MARK}\n"));
    let last = format!("{}{MARK}", both_chains(""));
    for source in [first, between, last] {
        assert_codes(&source, CONTROLS, &["KNR001", "KNR002"]);
    }
}

// ---- syntax errors are never suppressed ----

fn with_a_syntax_error(directive_on_error_line: &str, chain_suffix: &str) -> String {
    format!(
        "x = = 1  {directive_on_error_line}\n{}",
        knr001_chain("x", chain_suffix)
    )
}

#[test]
fn a_noqa_on_the_syntax_error_line_leaves_the_syntax_error_and_suppresses_the_chain() {
    for directive in ["# noqa", "# noqa: KNR001", "# knar: ignore[KNR001]"] {
        let source = with_a_syntax_error(directive, "  # noqa");
        assert_eq!(codes(&source), ["syntax-error"], "{directive}");
    }
}

#[test]
fn file_level_noqa_leaves_the_syntax_error_and_suppresses_the_chain() {
    for directive in ["# knar: noqa", "# knar: noqa: KNR001"] {
        let source = format!("{directive}\n{}", with_a_syntax_error("", ""));
        assert_eq!(codes(&source), ["syntax-error"], "{directive}");
    }
}

#[test]
fn syntax_error_control_with_plain_comments_the_syntax_error_and_the_chain_are_reported() {
    for control in ["# a comment", "# noqa: E501"] {
        let source = format!(
            "{control}\n{}",
            with_a_syntax_error(control, &format!("  {control}"))
        );
        assert_eq!(codes(&source), ["syntax-error", "KNR001"], "{control}");
    }
}
