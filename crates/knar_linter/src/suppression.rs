//! Suppression comments: `# noqa`, `# knar: ignore[...]` and the file-level `# knar: noqa`.
//!
//! Only comment tokens count, so the text of a string never suppresses anything. A line-level
//! directive suppresses the rule diagnostics whose range starts on the line where its comment
//! starts; a file-level directive, which must sit on a line of its own, suppresses them
//! everywhere. Syntax errors are never suppressed. A malformed directive suppresses nothing.

use knar_diagnostics::{Diagnostic, TextSize};
use knar_python::source_file::LineIndex;
use knar_python::trivia::{CommentRanges, is_python_whitespace};

/// Drops from `diagnostics` the rule diagnostics that a comment of `source` suppresses.
pub(crate) fn remove_suppressed(
    diagnostics: &mut Vec<Diagnostic>,
    source: &str,
    comment_ranges: &CommentRanges,
) {
    let suppressions = Suppressions::from_comments(source, comment_ranges);
    if suppressions.is_empty() {
        return;
    }
    let index = (!suppressions.lines.is_empty()).then(|| LineIndex::from_source_text(source));
    diagnostics.retain(|diagnostic| {
        let Some(code) = diagnostic.kind.code() else {
            return true;
        };
        let code = code.as_str();
        if suppressions.file.covers(code) {
            return false;
        }
        index
            .as_ref()
            .is_none_or(|index| !suppressions.covers_line(index, diagnostic.range.start(), code))
    })
}

/// The codes a directive names: every rule, or a list of codes (other tools' codes included).
#[derive(Debug, Default, PartialEq, Eq)]
struct Directive<'a> {
    all: bool,
    codes: Vec<&'a str>,
}

impl Directive<'_> {
    fn is_empty(&self) -> bool {
        !self.all && self.codes.is_empty()
    }

    fn covers(&self, code: &str) -> bool {
        self.all || self.codes.contains(&code)
    }
}

impl<'a> Directive<'a> {
    fn merge(&mut self, other: Directive<'a>) {
        self.all |= other.all;
        self.codes.extend(other.codes);
    }
}

/// The directives found in the comments of one file.
#[derive(Debug, Default)]
struct Suppressions<'a> {
    /// The file-level directives, merged.
    file: Directive<'a>,
    /// The line-level directives with the offset of their comment, in source order.
    lines: Vec<(TextSize, Directive<'a>)>,
}

impl<'a> Suppressions<'a> {
    fn from_comments(source: &'a str, comment_ranges: &CommentRanges) -> Self {
        let mut suppressions = Self::default();
        for range in comment_ranges {
            let text = &source[range];
            if !mentions_a_directive(text) {
                continue;
            }
            let line = parse_line_level(text);
            if !line.is_empty() {
                suppressions.lines.push((range.start(), line));
            }
            let file = parse_file_level(text);
            if !file.is_empty() && CommentRanges::is_own_line(range.start(), source) {
                suppressions.file.merge(file);
            }
        }
        suppressions
    }

    fn is_empty(&self) -> bool {
        self.file.is_empty() && self.lines.is_empty()
    }

    /// Whether the directive on the line of `offset`, if any, covers `code`.
    fn covers_line(&self, index: &LineIndex, offset: TextSize, code: &str) -> bool {
        let line = index.line_index(offset);
        self.lines
            .binary_search_by_key(&line, |(start, _)| index.line_index(*start))
            .is_ok_and(|found| self.lines[found].1.covers(code))
    }
}

/// Quick reject: whether `text` contains `noqa` or `knar` in any ASCII case.
fn mentions_a_directive(text: &str) -> bool {
    text.as_bytes()
        .windows(4)
        .any(|window| window.eq_ignore_ascii_case(b"noqa") || window.eq_ignore_ascii_case(b"knar"))
}

/// The `noqa` and `knar: ignore[...]` directives of one comment, searched at every `#`.
fn parse_line_level(comment: &str) -> Directive<'_> {
    let mut directive = Directive::default();
    for (at, _) in comment.match_indices('#') {
        let rest = &comment[at + 1..];
        parse_noqa(rest, &mut directive);
        if let Some(codes) = parse_ignore(rest) {
            directive.codes.extend(codes);
        }
    }
    directive
}

/// `noqa`, then end, whitespace or `#` (every rule) or `:` and codes, after the `#`.
fn parse_noqa<'a>(rest: &'a str, directive: &mut Directive<'a>) {
    if let Some(after) = strip_prefix_ignore_case(trim_whitespace_start(rest), "noqa") {
        parse_noqa_tail(after, true, directive);
    }
}

/// The part after `noqa`: a `:` and codes, or a bare directive when it ends there, at whitespace
/// or, when `hash_ends` is set, at a `#`. Anything else glued to `noqa` is not a directive.
fn parse_noqa_tail<'a>(after: &'a str, hash_ends: bool, directive: &mut Directive<'a>) {
    if let Some(list) = trim_whitespace_start(after).strip_prefix(':') {
        parse_code_list(list, &mut directive.codes);
    } else if after.is_empty()
        || after.starts_with(is_python_whitespace)
        || (hash_ends && after.starts_with('#'))
    {
        directive.all = true;
    }
}

/// `knar`, `:`, `ignore`, `[`, codes separated by `,`, `]`, after the `#`. `None` when the
/// directive is malformed.
fn parse_ignore(rest: &str) -> Option<Vec<&str>> {
    let rest = strip_prefix_ignore_case(trim_whitespace_start(rest), "knar")?;
    let rest = trim_whitespace_start(rest).strip_prefix(':')?;
    let rest = strip_prefix_ignore_case(trim_whitespace_start(rest), "ignore")?;
    let rest = trim_whitespace_start(rest).strip_prefix('[')?;
    let (inside, _) = rest.split_once(']')?;
    inside
        .split(',')
        .map(|item| item.trim_matches(is_python_whitespace))
        .map(|item| is_code(item).then_some(item))
        .collect()
}

/// The file-level `# knar: noqa` directive: the comment must start with it.
fn parse_file_level(comment: &str) -> Directive<'_> {
    let mut directive = Directive::default();
    let after = comment
        .strip_prefix('#')
        .map(trim_whitespace_start)
        .and_then(|rest| strip_prefix_ignore_case(rest, "knar"))
        .and_then(|rest| trim_whitespace_start(rest).strip_prefix(':'))
        .and_then(|rest| strip_prefix_ignore_case(trim_whitespace_start(rest), "noqa"));
    if let Some(after) = after {
        parse_noqa_tail(after, false, &mut directive);
    }
    directive
}

/// Pushes the codes at the start of `list`, separated by `,` and whitespace. The list ends at
/// the first token that is not a code.
fn parse_code_list<'a>(mut list: &'a str, codes: &mut Vec<&'a str>) {
    let is_separator = |c: char| c == ',' || is_python_whitespace(c);
    loop {
        list = list.trim_start_matches(is_separator);
        let end = list.find(is_separator).unwrap_or(list.len());
        let token = &list[..end];
        if !is_code(token) {
            return;
        }
        codes.push(token);
        list = &list[end..];
    }
}

/// Whether `token` has the shape of a rule code: upper-case letters, then digits.
fn is_code(token: &str) -> bool {
    let letters = token.bytes().take_while(u8::is_ascii_uppercase).count();
    let digits = token.len() - letters;
    letters > 0 && digits > 0 && token.as_bytes()[letters..].iter().all(u8::is_ascii_digit)
}

/// `text` without its leading `prefix`, compared in ASCII case-insensitive form. `prefix` must
/// be ASCII, so the cut is always on a character boundary.
fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.as_bytes().get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix.as_bytes())
        .then(|| &text[prefix.len()..])
}

fn trim_whitespace_start(text: &str) -> &str {
    text.trim_start_matches(is_python_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(comment: &str) -> Directive<'_> {
        parse_line_level(comment)
    }

    fn codes<'a>(list: &[&'a str]) -> Directive<'a> {
        Directive {
            all: false,
            codes: list.to_vec(),
        }
    }

    #[test]
    fn non_ascii_text_before_and_after_a_directive_is_safe() {
        assert_eq!(line("# é # noqa: KNR001"), codes(&["KNR001"]));
        assert_eq!(line("# noqa: KNR001 é"), codes(&["KNR001"]));
        assert!(line("# noqaé").is_empty());
        assert!(line("# 日本語 # knar: ignore[KNR001").is_empty());
        assert_eq!(line("# 日本語 # knar: ignore[KNR001]"), codes(&["KNR001"]));
        assert!(parse_file_level("# kna é").is_empty());
        assert!(parse_file_level("# knar: noqaé").is_empty());
    }

    #[test]
    fn a_comment_that_ends_inside_a_keyword_is_not_a_directive() {
        for comment in [
            "#",
            "# noq",
            "# knar",
            "# knar:",
            "# knar: ignor",
            "# knar: noq",
        ] {
            assert!(line(comment).is_empty(), "{comment}");
            assert!(parse_file_level(comment).is_empty(), "{comment}");
        }
    }

    #[test]
    fn several_directives_in_one_comment_are_merged() {
        let directive = line("# noqa: E501  # knar: ignore[KNR002]");
        assert_eq!(directive, codes(&["E501", "KNR002"]));
        assert!(line("# noqa: E501  # noqa").all);
    }

    #[test]
    fn the_code_list_ends_at_the_first_word_that_is_not_a_code() {
        assert_eq!(
            line("# noqa: KNR001, KNR002 reason, KNR003"),
            codes(&["KNR001", "KNR002"])
        );
    }

    #[test]
    fn the_shape_of_a_code() {
        for code in ["KNR001", "E501", "A1"] {
            assert!(is_code(code), "{code}");
        }
        for code in ["", "KNR", "001", "knr001", "KNR00a", "KNR001x", "É1"] {
            assert!(!is_code(code), "{code}");
        }
    }

    #[test]
    fn the_file_level_directive_must_start_the_comment() {
        assert!(parse_file_level("# knar: noqa").all);
        assert_eq!(parse_file_level("# knar: noqa: KNR001"), codes(&["KNR001"]));
        assert!(parse_file_level("# other # knar: noqa").is_empty());
        assert!(parse_file_level("# knar: noqa#x").is_empty());
    }
}
