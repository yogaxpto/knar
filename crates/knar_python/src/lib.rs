//! The Python parser and AST knar is built on.
//!
//! Every other knar crate reaches the `ruff_*` crates through this one, so the parser can be
//! swapped (for `tree-sitter-python`, say) without touching the rules.

pub use ruff_python_ast as ast;
pub use ruff_python_parser as parser;
pub use ruff_python_trivia as trivia;
pub use ruff_source_file as source_file;
pub use ruff_text_size as text_size;

#[cfg(test)]
mod tests {
    use super::parser;

    #[test]
    fn parses_a_match_statement() {
        let source = "match status:\n    case 200:\n        pass\n    case _:\n        pass\n";
        let parsed = parser::parse_module(source).expect("valid Python parses");
        assert_eq!(parsed.syntax().body.len(), 1);
    }

    #[test]
    fn reports_a_syntax_error() {
        assert!(parser::parse_module("if x ==:\n    pass\n").is_err());
    }
}
