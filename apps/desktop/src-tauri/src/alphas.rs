//! The Alphas screen's tools (roadmap 2.4 and 2.5): an alpha's stored checks, editing properties on
//! BRAIN for one alpha or many, comparing alphas side by side, the tags in use and exporting the
//! list as shown.

use pw_auto::properties::{EditError, EditReport, PropertyEdit, edit_properties};
use pw_store::alphas::{AlphaFilter, AlphaRow, CheckRow};
use pw_store::compare::Comparison;
use pw_store::export::{ExportFormat, Table};
use serde::Serialize;
use serde_json::{Value, json};

use crate::care::Exported;
use crate::core::{CmdResult, CommandError, Core};

/// The most rows one export writes.
const EXPORT_LIMIT: u32 = 50_000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagCount {
    pub tag: String,
    pub alphas: u32,
}

fn edit_error(e: EditError) -> CommandError {
    match e {
        EditError::Store(s) => s.into(),
        EditError::Session(s) => s.into(),
        EditError::Invalid(m) => CommandError::new("invalid", m),
    }
}

/// The list's rows as a table: what the screen shows plus the rest of each row.
fn table(rows: &[AlphaRow]) -> Table {
    let columns = [
        "alpha_id",
        "type",
        "name",
        "region",
        "delay",
        "universe",
        "neutralization",
        "status",
        "date_created",
        "date_submitted",
        "color",
        "category",
        "tags",
        "sharpe",
        "fitness",
        "turnover",
        "returns",
        "drawdown",
        "margin",
        "code",
        "selection",
        "combo",
    ];
    let n = |v: Option<f64>| v.map_or(Value::Null, |x| json!(x));
    Table {
        columns: columns.iter().map(|c| (*c).to_string()).collect(),
        rows: rows
            .iter()
            .map(|a| {
                let m = a.is.unwrap_or_default();
                vec![
                    json!(a.alpha_id),
                    json!(a.kind.clone().unwrap_or_else(|| "REGULAR".into())),
                    json!(a.name),
                    json!(a.region),
                    json!(a.delay),
                    json!(a.universe),
                    json!(a.neutralization),
                    json!(a.status),
                    json!(a.date_created),
                    json!(a.date_submitted),
                    json!(a.color),
                    json!(a.category),
                    json!(a.tags.join(" ")),
                    n(m.sharpe),
                    n(m.fitness),
                    n(m.turnover),
                    n(m.returns),
                    n(m.drawdown),
                    n(m.margin),
                    json!(a.code),
                    json!(a.selection),
                    json!(a.combo),
                ]
            })
            .collect(),
    }
}

impl Core {
    pub async fn alpha_checks(&self, alpha_id: &str) -> CmdResult<Vec<CheckRow>> {
        let (_, store) = self.gate().await?;
        Ok(store.alpha_checks(alpha_id)?)
    }

    /// Sets properties on BRAIN for each alpha, then in the mirror.
    pub async fn alphas_edit(&self, ids: Vec<String>, edit: PropertyEdit) -> CmdResult<EditReport> {
        let (_, store) = self.gate().await?;
        let report = edit_properties(self.session(), &store, Some(self.governor()), &ids, &edit)
            .await
            .map_err(edit_error)?;
        self.flush_calls().await;
        Ok(report)
    }

    pub async fn alphas_compare(&self, ids: Vec<String>) -> CmdResult<Comparison> {
        let (_, store) = self.gate().await?;
        Ok(store.compare_alphas(&ids)?)
    }

    pub async fn alpha_tags(&self) -> CmdResult<Vec<TagCount>> {
        let (_, store) = self.gate().await?;
        Ok(store
            .alpha_tags()?
            .into_iter()
            .map(|(tag, alphas)| TagCount { tag, alphas })
            .collect())
    }

    /// Writes the alphas a filter lists (every match, not only the rows on screen) to a CSV file in
    /// the exports folder.
    pub async fn alphas_export(&self, filter: AlphaFilter) -> CmdResult<Exported> {
        let (_, store) = self.gate().await?;
        let mut filter = filter;
        filter.limit = Some(EXPORT_LIMIT);
        filter.offset = None;
        let rows = store.alphas(&filter)?;
        let dir = self.exports_dir();
        std::fs::create_dir_all(&dir)
            .map_err(|e| CommandError::new("internal", format!("{}: {e}", dir.display())))?;
        let stamp = pw_store::backup::stamp(pw_store::now_ms());
        let path = dir.join(format!("pitwall-alphas-list-{stamp}.csv"));
        let file = std::fs::File::create(&path)
            .map_err(|e| CommandError::new("internal", format!("{}: {e}", path.display())))?;
        let written = table(&rows)
            .write(ExportFormat::Csv, &mut std::io::BufWriter::new(file))
            .map_err(|e| CommandError::new("internal", e.to_string()))?;
        Ok(Exported {
            what: "alphas",
            path: path.display().to_string(),
            rows: written,
        })
    }
}
