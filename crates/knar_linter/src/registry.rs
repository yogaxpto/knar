//! The rule registry: one `define_rules!` line per rule.

use knar_python::ast::PythonVersion;

/// Whether a rule's diagnostics carry a fix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FixAvailability {
    /// The rule never offers a fix.
    None,
    /// The rule offers a fix for some of its diagnostics.
    Sometimes,
    /// Every diagnostic of the rule carries a fix.
    Always,
}

impl FixAvailability {
    /// The lower-case name of the variant: `none`, `sometimes` or `always`.
    pub fn as_str(self) -> &'static str {
        match self {
            FixAvailability::None => "none",
            FixAvailability::Sometimes => "sometimes",
            FixAvailability::Always => "always",
        }
    }
}

impl std::fmt::Display for FixAvailability {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Generates the `Rule` enum and its metadata accessors from one entry per rule:
/// `(Variant, "KNR001", "rule-name", "summary text", FixAvailability::X, PythonVersion::PYxy),`.
macro_rules! define_rules {
    ($(($variant:ident, $code:literal, $name:literal, $summary:literal, $fix:expr, $min_version:expr)),* $(,)?) => {
        /// A lint rule.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Rule {
            $($variant,)*
        }

        impl Rule {
            /// Every rule, in declaration order.
            pub fn all() -> &'static [Rule] {
                &[$(Rule::$variant,)*]
            }

            /// The rule with this exact kebab-case name.
            pub fn from_name(name: &str) -> Option<Rule> {
                Self::all().iter().copied().find(|rule| rule.name() == name)
            }

            /// The rules a selector names: `ALL` is every rule, anything else the rules whose code
            /// starts with it (case-sensitive). An empty result means the selector is unknown.
            pub fn matching(selector: &str) -> Vec<Rule> {
                if selector == "ALL" {
                    return Self::all().to_vec();
                }
                if selector.is_empty() {
                    return Vec::new();
                }
                Self::all()
                    .iter()
                    .copied()
                    .filter(|rule| rule.code().as_str().starts_with(selector))
                    .collect()
            }

            /// The rule with this exact code.
            pub fn from_code(code: &str) -> Option<Rule> {
                Self::all()
                    .iter()
                    .copied()
                    .find(|rule| rule.code().as_str() == code)
            }

            /// The rule's code, as the diagnostics carry it.
            pub fn code(self) -> knar_diagnostics::RuleCode {
                match self {
                    $(Rule::$variant => knar_diagnostics::RuleCode::new($code),)*
                }
            }

            /// The rule's kebab-case name.
            pub fn name(self) -> &'static str {
                match self {
                    $(Rule::$variant => $name,)*
                }
            }

            /// The rule's one-line summary.
            pub fn summary(self) -> &'static str {
                match self {
                    $(Rule::$variant => $summary,)*
                }
            }

            /// Whether the rule's diagnostics carry a fix.
            pub fn fix_availability(self) -> $crate::registry::FixAvailability {
                match self {
                    $(Rule::$variant => $fix,)*
                }
            }

            /// The lowest target Python version the rule runs on.
            pub fn min_python_version(self) -> knar_python::ast::PythonVersion {
                match self {
                    $(Rule::$variant => $min_version,)*
                }
            }

            /// The rule's documentation page, embedded at compile time. The canonical page is
            /// `docs/rules/<CODE>.md`; the crate embeds its byte-identical mirror
            /// `crates/knar_linter/rule_docs/<CODE>.md`, because a packaged crate cannot reach
            /// files outside its folder (`tests/rule_docs.rs` keeps the two equal).
            pub fn docs(self) -> &'static str {
                match self {
                    $(Rule::$variant => include_str!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/rule_docs/",
                        $code,
                        ".md"
                    )),)*
                }
            }
        }
    };
}

define_rules! {
    (
        IfChainToMatch,
        "KNR001",
        "if-chain-to-match",
        "`if`/`elif` chain comparing one subject against literals can be a `match` statement",
        FixAvailability::Sometimes,
        PythonVersion::PY38
    ),
    (
        IsinstanceChainToMatch,
        "KNR002",
        "isinstance-chain-to-match",
        "`if`/`elif` chain of `isinstance` checks on one subject can be a `match` statement",
        FixAvailability::Sometimes,
        PythonVersion::PY310
    ),
}

#[cfg(test)]
mod tests {
    use knar_python::ast::PythonVersion;

    use super::{FixAvailability, Rule};

    #[test]
    fn the_registry_holds_exactly_the_two_rules_in_declaration_order() {
        assert_eq!(Rule::all().len(), 2);
        assert_eq!(Rule::all()[0], Rule::IfChainToMatch);
        let codes: Vec<&str> = Rule::all()
            .iter()
            .map(|rule| rule.code().as_str())
            .collect();
        assert_eq!(codes, ["KNR001", "KNR002"]);
    }

    #[test]
    fn from_code_finds_knr001_by_its_exact_code() {
        assert_eq!(Rule::from_code("KNR001"), Some(Rule::IfChainToMatch));
    }

    #[test]
    fn from_code_is_none_for_other_inputs() {
        assert_eq!(Rule::from_code("knr001"), None);
        assert_eq!(Rule::from_code(""), None);
        assert_eq!(Rule::from_code("knr002"), None);
        assert_eq!(Rule::from_code("KNR003"), None);
        assert_eq!(Rule::from_code("E501"), None);
    }

    #[test]
    fn from_code_finds_knr002_by_its_exact_code() {
        let rule = Rule::from_code("KNR002").expect("KNR002 is registered");
        assert_eq!(Some(rule), Rule::all().get(1).copied());
        assert_ne!(rule, Rule::IfChainToMatch);
    }

    #[test]
    fn if_chain_to_match_metadata() {
        let rule = Rule::IfChainToMatch;
        assert_eq!(rule.code().as_str(), "KNR001");
        assert_eq!(rule.name(), "if-chain-to-match");
        assert_eq!(
            rule.summary(),
            "`if`/`elif` chain comparing one subject against literals can be a `match` statement"
        );
        assert_eq!(rule.fix_availability(), FixAvailability::Sometimes);
        assert_eq!(rule.min_python_version(), PythonVersion::PY38);
    }

    #[test]
    fn isinstance_chain_to_match_metadata() {
        let rule = Rule::from_code("KNR002").expect("KNR002 is registered");
        assert_eq!(rule.code().as_str(), "KNR002");
        assert_eq!(rule.name(), "isinstance-chain-to-match");
        assert_eq!(
            rule.summary(),
            "`if`/`elif` chain of `isinstance` checks on one subject can be a `match` statement"
        );
        assert_eq!(rule.fix_availability(), FixAvailability::Sometimes);
        assert_eq!(rule.min_python_version(), PythonVersion::PY310);
    }

    #[test]
    fn every_registered_rule_round_trips_through_its_code() {
        for &rule in Rule::all() {
            assert_eq!(Rule::from_code(rule.code().as_str()), Some(rule));
        }
    }

    // from_name

    #[test]
    fn from_name_finds_each_rule_by_its_kebab_name() {
        assert_eq!(
            Rule::from_name("if-chain-to-match"),
            Some(Rule::IfChainToMatch)
        );
        assert_eq!(
            Rule::from_name("isinstance-chain-to-match"),
            Some(Rule::IsinstanceChainToMatch)
        );
    }

    #[test]
    fn from_name_is_none_for_an_unknown_name_and_for_a_code() {
        assert_eq!(Rule::from_name("no-such-rule"), None);
        assert_eq!(Rule::from_name("KNR001"), None);
        assert_eq!(Rule::from_name("KNR002"), None);
        assert_eq!(Rule::from_name(""), None);
        assert_eq!(Rule::from_name("if_chain_to_match"), None);
        assert_eq!(Rule::from_name("IF-CHAIN-TO-MATCH"), None);
        assert_eq!(Rule::from_name("if-chain-to-match "), None);
    }

    #[test]
    fn every_registered_rule_round_trips_through_its_name() {
        for &rule in Rule::all() {
            assert_eq!(Rule::from_name(rule.name()), Some(rule));
        }
    }

    // matching

    #[test]
    fn matching_a_shared_prefix_selects_both_rules() {
        assert_eq!(
            Rule::matching("KNR0"),
            vec![Rule::IfChainToMatch, Rule::IsinstanceChainToMatch]
        );
        assert_eq!(
            Rule::matching("KNR"),
            vec![Rule::IfChainToMatch, Rule::IsinstanceChainToMatch]
        );
        assert_eq!(
            Rule::matching("K"),
            vec![Rule::IfChainToMatch, Rule::IsinstanceChainToMatch]
        );
    }

    #[test]
    fn matching_a_full_code_selects_that_rule_only() {
        assert_eq!(Rule::matching("KNR001"), vec![Rule::IfChainToMatch]);
        assert_eq!(Rule::matching("KNR002"), vec![Rule::IsinstanceChainToMatch]);
    }

    #[test]
    fn matching_a_longer_prefix_selects_the_rule_it_starts() {
        assert_eq!(Rule::matching("KNR00"), Rule::matching("KNR0"));
        assert_eq!(Rule::matching("KNR002"), vec![Rule::IsinstanceChainToMatch]);
    }

    #[test]
    fn matching_all_selects_every_rule() {
        assert_eq!(Rule::matching("ALL"), Rule::all().to_vec());
    }

    #[test]
    fn matching_an_unknown_selector_is_empty() {
        assert_eq!(Rule::matching("KNR9"), Vec::<Rule>::new());
        assert_eq!(Rule::matching("KNR003"), Vec::<Rule>::new());
        assert_eq!(Rule::matching("KNR0010"), Vec::<Rule>::new());
        assert_eq!(Rule::matching("E501"), Vec::<Rule>::new());
    }

    #[test]
    fn matching_an_empty_selector_is_empty() {
        assert_eq!(Rule::matching(""), Vec::<Rule>::new());
    }

    #[test]
    fn matching_is_case_sensitive() {
        assert_eq!(Rule::matching("knr001"), Vec::<Rule>::new());
        assert_eq!(Rule::matching("knr"), Vec::<Rule>::new());
        assert_eq!(Rule::matching("all"), Vec::<Rule>::new());
        assert_eq!(Rule::matching("All"), Vec::<Rule>::new());
    }

    #[test]
    fn matching_does_not_take_a_rule_name() {
        assert_eq!(Rule::matching("if-chain-to-match"), Vec::<Rule>::new());
    }
}

#[cfg(test)]
mod one_rule {
    use knar_python::ast::PythonVersion;

    use super::FixAvailability;

    define_rules! {
        (Alpha, "KNR001", "alpha-rule", "Alpha summary.", FixAvailability::None, PythonVersion::PY37),
    }

    #[test]
    fn all_lists_the_rule() {
        assert_eq!(Rule::all(), &[Rule::Alpha]);
    }

    #[test]
    fn from_code_finds_the_rule_by_its_exact_code() {
        assert_eq!(Rule::from_code("KNR001"), Some(Rule::Alpha));
        assert_eq!(Rule::from_code("knr001"), None);
        assert_eq!(Rule::from_code("KNR002"), None);
        assert_eq!(Rule::from_code(""), None);
    }

    #[test]
    fn from_name_and_matching_follow_the_single_entry() {
        assert_eq!(Rule::from_name("alpha-rule"), Some(Rule::Alpha));
        assert_eq!(Rule::from_name("beta-rule"), None);
        assert_eq!(Rule::matching("KNR001"), vec![Rule::Alpha]);
        assert_eq!(Rule::matching("ALL"), vec![Rule::Alpha]);
        assert_eq!(Rule::matching("KNR002"), Vec::<Rule>::new());
        assert_eq!(Rule::matching(""), Vec::<Rule>::new());
    }

    #[test]
    fn metadata_comes_from_the_entry() {
        assert_eq!(Rule::Alpha.code().as_str(), "KNR001");
        assert_eq!(Rule::Alpha.code().to_string(), "KNR001");
        assert_eq!(Rule::Alpha.name(), "alpha-rule");
        assert_eq!(Rule::Alpha.summary(), "Alpha summary.");
        assert_eq!(Rule::Alpha.fix_availability(), FixAvailability::None);
        assert_eq!(Rule::Alpha.min_python_version(), PythonVersion::PY37);
    }

    #[test]
    fn docs_are_the_page_named_by_the_code() {
        assert_eq!(
            Rule::Alpha.docs(),
            include_str!("../../../docs/rules/KNR001.md")
        );
    }
}

#[cfg(test)]
mod two_rules {
    use knar_python::ast::PythonVersion;

    use super::FixAvailability;

    define_rules! {
        (Alpha, "KNR001", "alpha-rule", "Alpha summary.", FixAvailability::Always, PythonVersion::PY39),
        (Beta, "KNR002", "beta-rule", "Beta summary.", FixAvailability::Sometimes, PythonVersion::PY312),
    }

    #[test]
    fn all_lists_rules_in_declaration_order() {
        assert_eq!(Rule::all(), &[Rule::Alpha, Rule::Beta]);
    }

    #[test]
    fn each_rule_keeps_its_own_metadata() {
        assert_eq!(Rule::from_code("KNR002"), Some(Rule::Beta));
        assert_eq!(Rule::Beta.code().as_str(), "KNR002");
        assert_eq!(Rule::Beta.name(), "beta-rule");
        assert_eq!(Rule::Beta.summary(), "Beta summary.");
        assert_eq!(Rule::Alpha.name(), "alpha-rule");
    }

    #[test]
    fn from_name_finds_each_rule_by_its_own_name() {
        assert_eq!(Rule::from_name("alpha-rule"), Some(Rule::Alpha));
        assert_eq!(Rule::from_name("beta-rule"), Some(Rule::Beta));
        assert_eq!(Rule::from_name("gamma-rule"), None);
        assert_eq!(Rule::from_name("KNR001"), None);
    }

    #[test]
    fn matching_follows_the_entries_of_the_macro() {
        assert_eq!(Rule::matching("KNR0"), vec![Rule::Alpha, Rule::Beta]);
        assert_eq!(Rule::matching("KNR002"), vec![Rule::Beta]);
        assert_eq!(Rule::matching("ALL"), vec![Rule::Alpha, Rule::Beta]);
        assert_eq!(Rule::matching("KNR3"), Vec::<Rule>::new());
        assert_eq!(Rule::matching(""), Vec::<Rule>::new());
    }

    #[test]
    fn each_rule_keeps_its_own_fix_availability_and_minimum_version() {
        assert_eq!(Rule::Alpha.fix_availability(), FixAvailability::Always);
        assert_eq!(Rule::Alpha.min_python_version(), PythonVersion::PY39);
        assert_eq!(Rule::Beta.fix_availability(), FixAvailability::Sometimes);
        assert_eq!(Rule::Beta.min_python_version(), PythonVersion::PY312);
    }

    #[test]
    fn each_rule_embeds_the_page_named_by_its_own_code() {
        assert_eq!(
            Rule::Alpha.docs(),
            include_str!("../../../docs/rules/KNR001.md")
        );
        assert_eq!(
            Rule::Beta.docs(),
            include_str!("../../../docs/rules/KNR002.md")
        );
    }
}
