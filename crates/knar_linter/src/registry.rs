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
        PythonVersion::PY310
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
        assert_eq!(rule.min_python_version(), PythonVersion::PY310);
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
    fn metadata_comes_from_the_entry() {
        assert_eq!(Rule::Alpha.code().as_str(), "KNR001");
        assert_eq!(Rule::Alpha.code().to_string(), "KNR001");
        assert_eq!(Rule::Alpha.name(), "alpha-rule");
        assert_eq!(Rule::Alpha.summary(), "Alpha summary.");
        assert_eq!(Rule::Alpha.fix_availability(), FixAvailability::None);
        assert_eq!(Rule::Alpha.min_python_version(), PythonVersion::PY37);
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
    fn each_rule_keeps_its_own_fix_availability_and_minimum_version() {
        assert_eq!(Rule::Alpha.fix_availability(), FixAvailability::Always);
        assert_eq!(Rule::Alpha.min_python_version(), PythonVersion::PY39);
        assert_eq!(Rule::Beta.fix_availability(), FixAvailability::Sometimes);
        assert_eq!(Rule::Beta.min_python_version(), PythonVersion::PY312);
    }
}
