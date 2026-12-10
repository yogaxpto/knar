//! The rule docs embedded in the binary are the pages of `docs/rules/`, and every rule has one.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use knar_linter::{FixAvailability, Rule};

/// `docs/rules/` at the repository root.
fn docs_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/rules")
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
