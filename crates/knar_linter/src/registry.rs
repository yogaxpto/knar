//! The rule registry: one `define_rules!` line per rule.

/// Generates the `Rule` enum and its metadata accessors from one entry per rule:
/// `(Variant, "KNR001", "rule-name", "summary text"),`.
macro_rules! define_rules {
    ($(($variant:ident, $code:literal, $name:literal, $summary:literal)),* $(,)?) => {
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
        }
    };
}

define_rules! {}

#[cfg(test)]
mod tests {
    use super::Rule;

    #[test]
    fn no_rules_are_registered_in_m1() {
        assert!(Rule::all().is_empty());
    }

    #[test]
    fn from_code_is_none_for_every_input_in_m1() {
        assert_eq!(Rule::from_code("KNR001"), None);
        assert_eq!(Rule::from_code(""), None);
        assert_eq!(Rule::from_code("E501"), None);
    }
}

#[cfg(test)]
mod one_rule {
    define_rules! {
        (Alpha, "KNR001", "alpha-rule", "Alpha summary."),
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
    }
}

#[cfg(test)]
mod two_rules {
    define_rules! {
        (Alpha, "KNR001", "alpha-rule", "Alpha summary."),
        (Beta, "KNR002", "beta-rule", "Beta summary."),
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
}
