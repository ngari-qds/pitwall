//! `fx lint`, `fx fmt`, `fx hash`: offline Fast Expression tools.

use pw_fx::{CheckOptions, NoCatalog, Scope, Severity, line_col};
use serde_json::json;

use crate::{EXIT_FAILURE, Env, FxCommand, FxScope, OnOff, Outcome, failure, read_input};

impl From<FxScope> for Scope {
    fn from(s: FxScope) -> Self {
        match s {
            FxScope::Regular => Scope::Regular,
            FxScope::Selection => Scope::Selection,
            FxScope::Combo => Scope::Combo,
        }
    }
}

pub fn run(env: &Env, cmd: &FxCommand) -> Result<Outcome, Outcome> {
    match cmd {
        FxCommand::Lint {
            file,
            scope,
            neutralization,
            nan_handling,
        } => {
            let source = read_input(env, file.as_ref()).map_err(failure)?;
            let options = CheckOptions {
                scope: (*scope).into(),
                neutralization: neutralization.as_ref().map(|n| n.to_ascii_uppercase()),
                nan_handling: nan_handling.map(|v| v == OnOff::On),
                ..CheckOptions::default()
            };
            let report = pw_fx::check(&source, &NoCatalog, &options);
            let name = file
                .as_ref()
                .map_or("<stdin>".to_string(), |p| p.display().to_string());
            let mut lines: Vec<String> = report
                .diagnostics
                .iter()
                .map(|d| {
                    let at = line_col(&source, d.span.start);
                    let level = match d.severity {
                        Severity::Error => "error",
                        Severity::Warning => "warning",
                        Severity::Info => "note",
                    };
                    let mut s = format!(
                        "{name}:{}:{}: {level}[{}]: {}",
                        at.line, at.column, d.code, d.message
                    );
                    if let Some(fix) = &d.fix {
                        if fix.title.contains(&fix.replacement) {
                            s.push_str(&format!("\n    fix: {}", fix.title));
                        } else {
                            s.push_str(&format!("\n    fix: {}: {}", fix.title, fix.replacement));
                        }
                    }
                    s
                })
                .collect();
            let ok = report.is_simulatable();
            lines.push(if ok {
                format!("{name}: ready to simulate")
            } else {
                format!("{name}: not simulatable until the errors are fixed")
            });
            Ok(Outcome {
                human: lines.join("\n"),
                json: json!({ "simulatable": ok, "diagnostics": report.diagnostics, "canonical": report.canonical,
                              "analysis": report.analysis }),
                code: if ok { 0 } else { EXIT_FAILURE },
            })
        }
        FxCommand::Fmt { file, check } => {
            let source = read_input(env, file.as_ref()).map_err(failure)?;
            let formatted = pw_fx::format(&source).map_err(|diags| {
                let first = diags.first().map_or_else(String::new, |d| {
                    let at = line_col(&source, d.span.start);
                    format!(" at {}:{}: {}", at.line, at.column, d.message)
                });
                failure(anyhow::anyhow!(
                    "cannot format an expression with syntax errors{first}"
                ))
            })?;
            let unchanged = formatted.trim_end() == source.trim_end();
            if *check {
                return Ok(Outcome {
                    human: if unchanged {
                        "already formatted".into()
                    } else {
                        "would reformat".into()
                    },
                    json: json!({ "formatted": unchanged }),
                    code: if unchanged { 0 } else { EXIT_FAILURE },
                });
            }
            Ok(Outcome::ok(
                formatted.trim_end().to_string(),
                json!({ "formatted": formatted }),
            ))
        }
        FxCommand::Hash { file } => {
            let source = read_input(env, file.as_ref()).map_err(failure)?;
            let c = pw_fx::canonical(&source).ok_or_else(|| {
                failure(anyhow::anyhow!(
                    "the expression does not parse; run `pitwall fx lint`"
                ))
            })?;
            Ok(Outcome::ok(
                format!(
                    "hash    {}\nfamily  {}\nform    {}",
                    c.hash, c.family_hash, c.text
                ),
                json!(c),
            ))
        }
    }
}
