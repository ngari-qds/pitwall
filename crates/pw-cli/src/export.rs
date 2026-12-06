//! `pitwall export …`: your records as tables, for a spreadsheet, a notebook or another tool.

use pw_store::export::{ExportFilter, ExportFormat, ExportKind};
use serde_json::{Value, json};

use crate::{Env, ExportArgs, Outcome, failure, signed_in};

fn err(e: impl std::fmt::Display) -> Outcome {
    failure(anyhow::anyhow!("{e}"))
}

pub async fn run(env: &Env, a: &ExportArgs) -> Result<Outcome, Outcome> {
    let kind = ExportKind::parse(&a.what).map_err(err)?;
    let format = ExportFormat::parse(&a.format).map_err(err)?;
    let ctx = signed_in(env).await?;
    let table = ctx
        .store
        .export_table(
            kind,
            &ExportFilter {
                region: a.region.clone(),
                delay: a.delay,
                status: a.status.clone(),
                hypothesis_id: a.hypothesis.clone(),
                alpha_ids: a.alphas.clone(),
            },
        )
        .map_err(err)?;
    if let Some(path) = &a.out {
        let file = std::fs::File::create(path).map_err(|e| err(format!("{}: {e}", path.display())))?;
        let mut out = std::io::BufWriter::new(file);
        let rows = table.write(format, &mut out).map_err(err)?;
        return Ok(Outcome::ok(
            format!("Wrote {rows} row(s) of {} to {}.", kind.as_str(), path.display()),
            json!({ "what": kind.as_str(), "rows": rows, "path": path, "columns": table.columns }),
        ));
    }
    let mut text = Vec::new();
    table.write(format, &mut text).map_err(err)?;
    let rows: Vec<Value> = table
        .rows
        .iter()
        .map(|r| Value::Object(table.columns.iter().cloned().zip(r.iter().cloned()).collect()))
        .collect();
    Ok(Outcome::ok(
        String::from_utf8_lossy(&text).trim_end().to_string(),
        json!({ "what": kind.as_str(), "rows": rows }),
    ))
}
