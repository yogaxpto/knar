//! The settings a lint run reads.

use knar_python::ast::PythonVersion;

use crate::registry::Rule;

/// The Python version assumed when neither the command line nor the project names one.
pub const DEFAULT_TARGET_VERSION: PythonVersion = PythonVersion::PY310;

/// The fewest arms (`if`, `elif`s and `else`) a chain needs to be reported, unless configured.
pub const DEFAULT_MIN_BRANCHES: usize = 3;

/// A set of rules, one bit per rule of the registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuleSet {
    bits: u64,
}

impl RuleSet {
    /// The set with no rule.
    pub fn empty() -> Self {
        Self { bits: 0 }
    }

    /// The set with every registered rule.
    pub fn all() -> Self {
        Rule::all().iter().copied().collect()
    }

    /// Whether `rule` is in the set.
    pub fn contains(self, rule: Rule) -> bool {
        self.bits & Self::bit(rule) != 0
    }

    /// Adds `rule`.
    pub fn insert(&mut self, rule: Rule) {
        self.bits |= Self::bit(rule);
    }

    /// Removes `rule`.
    pub fn remove(&mut self, rule: Rule) {
        self.bits &= !Self::bit(rule);
    }

    /// Whether the set holds no rule.
    pub fn is_empty(self) -> bool {
        self.bits == 0
    }

    /// How many rules the set holds.
    pub fn len(self) -> usize {
        self.bits.count_ones() as usize
    }

    /// The rules of the set, in registry order.
    pub fn iter(self) -> impl Iterator<Item = Rule> {
        Rule::all()
            .iter()
            .copied()
            .filter(move |&rule| self.contains(rule))
    }

    fn bit(rule: Rule) -> u64 {
        1 << (rule as u32)
    }
}

impl FromIterator<Rule> for RuleSet {
    fn from_iter<I: IntoIterator<Item = Rule>>(rules: I) -> Self {
        let mut set = Self::empty();
        for rule in rules {
            set.insert(rule);
        }
        set
    }
}

/// The options of a rule that reports an `if`/`elif` chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChainOptions {
    /// The fewest arms (`if`, `elif`s and `else`) a chain needs to be reported.
    pub min_branches: usize,
}

impl Default for ChainOptions {
    fn default() -> Self {
        Self {
            min_branches: DEFAULT_MIN_BRANCHES,
        }
    }
}

/// The options of each rule that has some.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RuleOptions {
    /// Options of `if-chain-to-match` (KNR001).
    pub if_chain_to_match: ChainOptions,
    /// Options of `isinstance-chain-to-match` (KNR002).
    pub isinstance_chain_to_match: ChainOptions,
}

/// What a lint run is configured with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinterSettings {
    /// The oldest Python version the code must run on; rules that need a newer one do not run.
    pub target_version: PythonVersion,
    /// The rules that run.
    pub rules: RuleSet,
    /// The options of the rules.
    pub rule_options: RuleOptions,
}

impl Default for LinterSettings {
    fn default() -> Self {
        Self {
            target_version: DEFAULT_TARGET_VERSION,
            rules: RuleSet::all(),
            rule_options: RuleOptions::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use knar_python::ast::PythonVersion;

    use super::{
        ChainOptions, DEFAULT_MIN_BRANCHES, DEFAULT_TARGET_VERSION, LinterSettings, RuleOptions,
        RuleSet,
    };
    use crate::Rule;

    // RuleSet

    #[test]
    fn an_empty_set_holds_no_rule() {
        let set = RuleSet::empty();
        assert!(set.is_empty());
        assert_eq!(set.len(), 0);
        assert_eq!(set.iter().count(), 0);
        for &rule in Rule::all() {
            assert!(!set.contains(rule), "{rule:?}");
        }
    }

    #[test]
    fn the_full_set_holds_every_rule() {
        let set = RuleSet::all();
        assert!(!set.is_empty());
        assert_eq!(set.len(), Rule::all().len());
        for &rule in Rule::all() {
            assert!(set.contains(rule), "{rule:?}");
        }
    }

    #[test]
    fn insert_adds_one_rule_and_leaves_the_others_out() {
        let mut set = RuleSet::empty();
        set.insert(Rule::IsinstanceChainToMatch);
        assert!(set.contains(Rule::IsinstanceChainToMatch));
        assert!(!set.contains(Rule::IfChainToMatch));
        assert_eq!(set.len(), 1);
        assert!(!set.is_empty());
    }

    #[test]
    fn inserting_a_rule_twice_counts_it_once() {
        let mut set = RuleSet::empty();
        set.insert(Rule::IfChainToMatch);
        set.insert(Rule::IfChainToMatch);
        assert_eq!(set.len(), 1);
        assert_eq!(set.iter().count(), 1);
    }

    #[test]
    fn remove_drops_one_rule_and_keeps_the_others() {
        let mut set = RuleSet::all();
        set.remove(Rule::IfChainToMatch);
        assert!(!set.contains(Rule::IfChainToMatch));
        assert!(set.contains(Rule::IsinstanceChainToMatch));
        assert_eq!(set.len(), Rule::all().len() - 1);
    }

    #[test]
    fn removing_an_absent_rule_changes_nothing() {
        let mut set = RuleSet::empty();
        set.insert(Rule::IfChainToMatch);
        set.remove(Rule::IsinstanceChainToMatch);
        assert_eq!(set.len(), 1);
        assert!(set.contains(Rule::IfChainToMatch));
        set.remove(Rule::IfChainToMatch);
        set.remove(Rule::IfChainToMatch);
        assert!(set.is_empty());
    }

    #[test]
    fn iter_yields_the_rules_in_registry_order_whatever_the_insertion_order() {
        let mut set = RuleSet::empty();
        set.insert(Rule::IsinstanceChainToMatch);
        set.insert(Rule::IfChainToMatch);
        let rules: Vec<Rule> = set.iter().collect();
        assert_eq!(
            rules,
            vec![Rule::IfChainToMatch, Rule::IsinstanceChainToMatch]
        );
        assert_eq!(rules, Rule::all().to_vec());
    }

    #[test]
    fn iter_over_the_full_set_is_every_rule_in_registry_order() {
        let rules: Vec<Rule> = RuleSet::all().iter().collect();
        assert_eq!(rules, Rule::all().to_vec());
    }

    #[test]
    fn iter_skips_a_removed_rule() {
        let mut set = RuleSet::all();
        set.remove(Rule::IfChainToMatch);
        let rules: Vec<Rule> = set.iter().collect();
        assert_eq!(rules, vec![Rule::IsinstanceChainToMatch]);
    }

    #[test]
    fn a_set_collects_from_an_iterator_of_rules() {
        let set: RuleSet = [Rule::IsinstanceChainToMatch].into_iter().collect();
        assert_eq!(set.len(), 1);
        assert!(set.contains(Rule::IsinstanceChainToMatch));
        assert!(!set.contains(Rule::IfChainToMatch));

        let none: RuleSet = Vec::<Rule>::new().into_iter().collect();
        assert_eq!(none, RuleSet::empty());

        let every: RuleSet = Rule::all().iter().copied().collect();
        assert_eq!(every, RuleSet::all());
    }

    #[test]
    fn collecting_a_repeated_rule_counts_it_once() {
        let set: RuleSet = [Rule::IfChainToMatch, Rule::IfChainToMatch]
            .into_iter()
            .collect();
        assert_eq!(set.len(), 1);
    }

    #[test]
    fn sets_with_the_same_rules_are_equal_and_a_copy_is_independent() {
        let mut built = RuleSet::empty();
        built.insert(Rule::IfChainToMatch);
        built.insert(Rule::IsinstanceChainToMatch);
        assert_eq!(built, RuleSet::all());

        let copy = built;
        built.remove(Rule::IfChainToMatch);
        assert_ne!(copy, built);
        assert!(copy.contains(Rule::IfChainToMatch));
    }

    // Defaults

    #[test]
    fn the_default_minimum_of_branches_is_three() {
        assert_eq!(DEFAULT_MIN_BRANCHES, 3);
    }

    #[test]
    fn chain_options_default_to_the_default_minimum_of_branches() {
        assert_eq!(ChainOptions::default().min_branches, DEFAULT_MIN_BRANCHES);
    }

    #[test]
    fn the_default_rule_options_give_both_rules_three_branches() {
        let options = RuleOptions::default();
        assert_eq!(options.if_chain_to_match.min_branches, 3);
        assert_eq!(options.isinstance_chain_to_match.min_branches, 3);
    }

    #[test]
    fn the_default_settings_target_python_3_10_and_enable_every_rule_with_three_branches() {
        let settings = LinterSettings::default();
        assert_eq!(settings.target_version, PythonVersion::PY310);
        assert_eq!(settings.target_version, DEFAULT_TARGET_VERSION);
        assert_eq!(settings.rules, RuleSet::all());
        assert_eq!(settings.rule_options, RuleOptions::default());
        assert_eq!(settings.rule_options.if_chain_to_match.min_branches, 3);
        assert_eq!(
            settings.rule_options.isinstance_chain_to_match.min_branches,
            3
        );
    }

    #[test]
    fn the_options_of_the_two_rules_are_independent() {
        let options = RuleOptions {
            if_chain_to_match: ChainOptions { min_branches: 2 },
            ..RuleOptions::default()
        };
        assert_eq!(options.if_chain_to_match.min_branches, 2);
        assert_eq!(options.isinstance_chain_to_match.min_branches, 3);
        assert_ne!(options, RuleOptions::default());
    }
}
