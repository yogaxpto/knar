//! `knar rule <CODE|name>` and `knar rules`: the rule pages and the rule list.
//!
//! Everything printed comes from the `knar_linter` registry; nothing here repeats a rule's
//! metadata.

use std::io::{self, Write};

use anyhow::{Result, bail};
use knar_linter::Rule;
use serde::Serialize;

use crate::args::{RuleArgs, RuleOutputFormat, RulesArgs};
use crate::printer::write_stdout;

/// A rule's metadata, as `knar rules --output-format json` lists it.
#[derive(Serialize)]
struct JsonRule {
    code: &'static str,
    name: &'static str,
    summary: &'static str,
    fix: &'static str,
    min_python: String,
}

impl JsonRule {
    fn new(rule: Rule) -> Self {
        Self {
            code: rule.code().as_str(),
            name: rule.name(),
            summary: rule.summary(),
            fix: rule.fix_availability().as_str(),
            min_python: min_python(rule),
        }
    }
}

/// A rule's metadata and page, as `knar rule <X> --output-format json` prints them.
#[derive(Serialize)]
struct JsonRuleWithDocs {
    code: &'static str,
    name: &'static str,
    summary: &'static str,
    fix: &'static str,
    min_python: String,
    docs: &'static str,
}

impl JsonRuleWithDocs {
    fn new(rule: Rule) -> Self {
        let JsonRule {
            code,
            name,
            summary,
            fix,
            min_python,
        } = JsonRule::new(rule);
        Self {
            code,
            name,
            summary,
            fix,
            min_python,
            docs: rule.docs(),
        }
    }
}

/// The lowest Python version of a rule, as `3.10`.
fn min_python(rule: Rule) -> String {
    let version = rule.min_python_version();
    format!("{}.{}", version.major, version.minor)
}

/// `knar rule <CODE|name>`: the rule's page, or its metadata and page as JSON.
pub fn rule(args: &RuleArgs) -> Result<()> {
    let Some(rule) = Rule::from_code(&args.rule).or_else(|| Rule::from_name(&args.rule)) else {
        bail!("unknown rule `{}`", args.rule);
    };
    write_stdout(|out| match args.output_format {
        RuleOutputFormat::Text => out.write_all(rule.docs().as_bytes()),
        RuleOutputFormat::Json => write_json(out, &JsonRuleWithDocs::new(rule)),
    })
}

/// `knar rules`: one line per rule, or the metadata of every rule as JSON.
pub fn rules(args: &RulesArgs) -> Result<()> {
    write_stdout(|out| match args.output_format {
        RuleOutputFormat::Text => write_list(out),
        RuleOutputFormat::Json => {
            let items: Vec<JsonRule> = Rule::all()
                .iter()
                .map(|&rule| JsonRule::new(rule))
                .collect();
            write_json(out, &items)
        }
    })
}

fn write_list(out: &mut impl Write) -> io::Result<()> {
    let width = Rule::all()
        .iter()
        .map(|rule| rule.name().len())
        .max()
        .unwrap_or(0);
    for &rule in Rule::all() {
        writeln!(
            out,
            "{}  {:<width$}  fix: {:<9}  python >= {}",
            rule.code(),
            rule.name(),
            rule.fix_availability(),
            min_python(rule),
        )?;
    }
    Ok(())
}

fn write_json(out: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    serde_json::to_writer_pretty(&mut *out, value)?;
    writeln!(out)
}
