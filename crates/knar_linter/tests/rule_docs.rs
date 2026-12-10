//! The rule docs embedded in the binary are the pages of `docs/rules/`, and every rule has one.
//!
//! The crate embeds them from its own mirror `crates/knar_linter/rule_docs/` (a packaged crate cannot
//! reach files outside its folder); `docs/rules/` stays canonical and the mirror is a byte-identical copy.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use knar_linter::{FixAvailability, Rule};

/// `docs/rules/` at the repository root.
fn docs_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/rules")
}

/// `crates/knar_linter/rule_docs/`: the crate's own copy of `docs/rules/`, embedded by `Rule::docs()`.
fn mirror_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("rule_docs")
}

/// The names of every file in the mirror folder; an empty set when the folder does not exist.
fn mirror_file_names() -> BTreeSet<String> {
    let dir = mirror_dir();
    let Ok(entries) = fs::read_dir(&dir) else {
        return BTreeSet::new();
    };
    entries
        .map(|entry| entry.expect("a readable directory entry"))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect()
}

/// The file names `<CODE>.md` of every registered rule.
fn expected_mirror_file_names() -> BTreeSet<String> {
    Rule::all()
        .iter()
        .map(|rule| format!("{}.md", rule.code().as_str()))
        .collect()
}

/// The file stems of every `*.md` page in `docs/rules/`.
fn doc_page_stems() -> BTreeSet<String> {
    let dir = docs_dir();
    fs::read_dir(&dir)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", dir.display()))
        .map(|entry| entry.expect("a readable directory entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .map(|path| {
            path.file_stem()
                .expect("a markdown file has a stem")
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

#[test]
fn every_rule_embeds_its_docs_page_exactly() {
    for rule in Rule::all() {
        let code = rule.code();
        let path = docs_dir().join(format!("{}.md", code.as_str()));
        let on_disk = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        assert_eq!(
            rule.docs(),
            on_disk,
            "the embedded docs of {} differ from {}",
            code.as_str(),
            path.display()
        );
    }
}

#[test]
fn every_rules_docs_start_with_its_name_and_code() {
    for rule in Rule::all() {
        let code = rule.code();
        let expected = format!("# {} ({})", rule.name(), code.as_str());
        assert_eq!(
            rule.docs().lines().next(),
            Some(expected.as_str()),
            "the first line of the docs of {} is not `{expected}`",
            code.as_str()
        );
    }
}

#[test]
fn every_rule_has_a_docs_page() {
    let pages = doc_page_stems();
    let missing: Vec<&str> = Rule::all()
        .iter()
        .map(|rule| rule.code().as_str())
        .filter(|code| !pages.contains(*code))
        .collect();
    assert!(
        missing.is_empty(),
        "rules without a page in docs/rules/: {}",
        missing
            .iter()
            .map(|code| format!("{code}.md"))
            .collect::<Vec<_>>()
            .join(", ")
    );
}

#[test]
fn every_docs_page_belongs_to_a_registered_rule() {
    let orphans: Vec<String> = doc_page_stems()
        .into_iter()
        .filter(|stem| Rule::from_code(stem).is_none())
        .map(|stem| format!("{stem}.md"))
        .collect();
    assert!(
        orphans.is_empty(),
        "pages in docs/rules/ whose stem is not a registered rule code: {}",
        orphans.join(", ")
    );
}

#[test]
fn the_mirror_holds_a_page_for_every_registered_rule() {
    let present = mirror_file_names();
    let missing: Vec<String> = expected_mirror_file_names()
        .into_iter()
        .filter(|name| !present.contains(name))
        .collect();
    assert!(
        missing.is_empty(),
        "rule docs missing from the crate's mirror: {}",
        missing
            .iter()
            .map(|name| format!("copy docs/rules/{name} to crates/knar_linter/rule_docs/{name}"))
            .collect::<Vec<_>>()
            .join("; ")
    );
}

#[test]
fn the_mirror_holds_nothing_but_the_registered_rules_pages() {
    let expected = expected_mirror_file_names();
    let extra: Vec<String> = mirror_file_names()
        .into_iter()
        .filter(|name| !expected.contains(name))
        .collect();
    assert!(
        extra.is_empty(),
        "files in crates/knar_linter/rule_docs/ that are not `<CODE>.md` of a registered rule \
         (delete them, or add the rule): {}",
        extra.join(", ")
    );
}

#[test]
fn every_mirror_page_is_byte_identical_to_its_docs_page() {
    let mut problems = Vec::new();
    for name in expected_mirror_file_names() {
        let canonical = docs_dir().join(&name);
        let mirror = mirror_dir().join(&name);
        let canonical_bytes = fs::read(&canonical)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", canonical.display()));
        match fs::read(&mirror) {
            Ok(bytes) if bytes == canonical_bytes => {}
            Ok(_) => problems.push(format!(
                "crates/knar_linter/rule_docs/{name} differs from docs/rules/{name}: \
                 copy docs/rules/{name} to crates/knar_linter/rule_docs/{name}"
            )),
            Err(error) => problems.push(format!(
                "cannot read crates/knar_linter/rule_docs/{name} ({error}): \
                 copy docs/rules/{name} to crates/knar_linter/rule_docs/{name}"
            )),
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_rule_embeds_its_mirror_page_exactly() {
    for rule in Rule::all() {
        let code = rule.code();
        let path = mirror_dir().join(format!("{}.md", code.as_str()));
        let on_disk = fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!(
                "cannot read {} ({error}): copy docs/rules/{code}.md to \
                 crates/knar_linter/rule_docs/{code}.md",
                path.display(),
                code = code.as_str()
            )
        });
        assert_eq!(
            rule.docs(),
            on_disk,
            "the embedded docs of {} differ from {}",
            code.as_str(),
            path.display()
        );
    }
}

#[test]
fn fix_availability_as_str_names_each_variant() {
    assert_eq!(FixAvailability::None.as_str(), "none");
    assert_eq!(FixAvailability::Sometimes.as_str(), "sometimes");
    assert_eq!(FixAvailability::Always.as_str(), "always");
}

#[test]
fn fix_availability_displays_as_its_as_str() {
    assert_eq!(FixAvailability::None.to_string(), "none");
    assert_eq!(FixAvailability::Sometimes.to_string(), "sometimes");
    assert_eq!(FixAvailability::Always.to_string(), "always");
}
