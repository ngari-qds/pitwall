//! # pw-fx: the Fast Expression compiler
//!
//! Parses BRAIN Fast Expression programs, formats them, computes a canonical semantic hash (so
//! cosmetically different text never costs quota twice), analyses what an expression uses, and runs
//! correctness checks and research-hygiene lints.
//!
//! ```
//! use pw_fx::{check, CheckOptions, NoCatalog};
//!
//! let report = check("a = ts_mean(close, 37); rank(-a)", &NoCatalog, &CheckOptions::default());
//! assert!(report.is_simulatable());
//! assert!(report.diagnostics.iter().any(|d| d.code == "FX0101")); // unusual window
//! let canonical = report.canonical.unwrap();
//! assert_eq!(canonical.text, "(rank (neg (ts_mean close 37)))");
//! ```
//!
//! Diagnostic codes: `FX0001`–`FX0099` are correctness problems (syntax, unknown names, types,
//! arity); `FX0101` and up are research-hygiene lints.

pub mod analysis;
pub mod ast;
pub mod canon;
pub mod catalog;
pub mod diagnostic;
pub mod keywords;
pub mod lexer;
pub mod lint;
pub mod meaning;
pub mod parser;
pub mod printer;
pub mod span;
pub mod steps;

use serde::Serialize;

pub use analysis::{Analysis, Structure};
pub use canon::Canonical;
pub use catalog::{
    Catalog, FieldInfo, FieldKind, MemoryCatalog, NoCatalog, OperatorInfo, Param, Refusal, Scope, Signature,
};
pub use diagnostic::{Diagnostic, Fix, Severity};
pub use keywords::complete_keywords;
pub use lint::LintOptions;
pub use parser::{Parsed, parse};
pub use span::{LineCol, Span, line_col};

/// Options for [`check`].
pub type CheckOptions = LintOptions;

/// Everything Pitwall knows about one expression after a check.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    /// All diagnostics, sorted by position: syntax, semantic and lint.
    pub diagnostics: Vec<Diagnostic>,
    /// Present when the program parsed without errors.
    pub analysis: Option<Analysis>,
    /// Present when the program parsed without errors.
    pub canonical: Option<Canonical>,
    /// Formatted source, present when the program parsed without errors.
    pub formatted: Option<String>,
}

impl Report {
    /// True when nothing at error severity was found, so the expression is worth a simulation.
    pub fn is_simulatable(&self) -> bool {
        self.canonical.is_some() && !diagnostic::has_errors(&self.diagnostics)
    }

    /// Stricter, for what Pitwall drafts itself: simulatable, and none of the meaning warnings a
    /// researcher would not mean ([`meaning::DRAFT_REJECTS`]: mixed units, a number as a
    /// condition, a condition as the alpha, `log` of a value that can be negative).
    pub fn fit_to_draft(&self) -> bool {
        self.is_simulatable()
            && !self
                .diagnostics
                .iter()
                .any(|d| meaning::DRAFT_REJECTS.contains(&d.code))
    }
}

/// Parses, analyses, lints, canonicalises and formats `source`.
pub fn check(source: &str, catalog: &dyn Catalog, options: &CheckOptions) -> Report {
    let parsed = parse(source);
    let mut diagnostics = parsed.diagnostics;
    if diagnostic::has_errors(&diagnostics) {
        diagnostics.sort_by_key(|d| (d.span.start, d.span.end));
        return Report {
            diagnostics,
            analysis: None,
            canonical: None,
            formatted: None,
        };
    }
    let (analysis, semantic) = analysis::analyse(&parsed.program, catalog, options.scope);
    diagnostics.extend(semantic);
    diagnostics.extend(lint::lint(&parsed.program, source, &analysis, options));
    diagnostics.sort_by_key(|d| (d.span.start, d.span.end, std::cmp::Reverse(d.severity)));
    Report {
        diagnostics,
        canonical: canon::canonicalize(&parsed.program),
        formatted: Some(printer::format_program(&parsed.program)),
        analysis: Some(analysis),
    }
}

/// Formats `source`, or returns its syntax errors.
pub fn format(source: &str) -> Result<String, Vec<Diagnostic>> {
    let parsed = parse(source);
    if diagnostic::has_errors(&parsed.diagnostics) {
        return Err(parsed.diagnostics);
    }
    Ok(printer::format_program(&parsed.program))
}

/// The canonical identity of `source`, or `None` if it does not parse.
pub fn canonical(source: &str) -> Option<Canonical> {
    let parsed = parse(source);
    if diagnostic::has_errors(&parsed.diagnostics) {
        return None;
    }
    canon::canonicalize(&parsed.program)
}
