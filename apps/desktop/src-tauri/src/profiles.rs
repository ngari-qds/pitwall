//! Field profiles for the desktop app: what Pitwall reads each field of a dataset to be (kind and
//! cadence), your corrections, and the AI Engineer's classification of a whole dataset.

use pw_auto::Crew;
use pw_auto::profiles::{Cadence, Kind};
use pw_store::catalog::PoolField;
use serde::Serialize;
use serde_json::json;

use crate::core::{CmdResult, CommandError, Core};

/// A field as the generator reads it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldProfileView {
    pub id: String,
    pub description: Option<String>,
    /// BRAIN's type (`MATRIX`, `VECTOR`, `GROUP`).
    pub field_type: String,
    pub kind: Kind,
    pub cadence: Cadence,
    /// `rules`, `ai` or `you`.
    pub source: pw_auto::profiles::Source,
    /// In words: `size or amount · slow`.
    pub summary: String,
}

/// What the AI did with a dataset.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Classified {
    pub fields: usize,
    pub changed: usize,
    pub by: String,
}

fn invalid(m: impl Into<String>) -> CommandError {
    CommandError::new("invalid", m)
}

/// The dataset's fields as pool fields (their best coverage across scopes).
fn dataset_fields(page: &pw_store::intel::DatasetPage) -> Vec<PoolField> {
    page.fields
        .iter()
        .map(|f| PoolField {
            underutilized: None,
            dataset_underutilized: None,
            id: f.id.clone(),
            kind: f.kind.clone(),
            description: f.description.clone(),
            dataset_id: Some(page.id.clone()),
            category: page.category.clone(),
            coverage: f.coverage.values().copied().reduce(f64::max),
            user_count: f.user_count,
            alpha_count: f.alpha_count,
            value_score: None,
        })
        .collect()
}

impl Core {
    /// Every field of a dataset with the profile the generator uses (rules, the AI's reading, or yours).
    pub async fn field_profiles(&self, dataset_id: &str) -> CmdResult<Vec<FieldProfileView>> {
        let (_, store) = self.gate().await?;
        let page = store.dataset_page(dataset_id)?;
        let fields = dataset_fields(&page);
        let profiles = pw_auto::profiles::profiles(fields.iter(), &pw_auto::profiles::load_overrides(&store));
        Ok(fields
            .into_iter()
            .filter_map(|f| {
                let p = profiles.get(&f.id)?;
                Some(FieldProfileView {
                    summary: p.summary(),
                    kind: p.kind,
                    cadence: p.cadence,
                    source: p.source,
                    id: f.id,
                    description: f.description,
                    field_type: f.kind,
                })
            })
            .collect())
    }

    /// Your correction of a field's kind and cadence (both `None`: back to Pitwall's reading).
    pub async fn field_profile_set(
        &self,
        field_id: &str,
        kind: Option<String>,
        cadence: Option<String>,
    ) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        if let Some(k) = &kind
            && Kind::parse(k).is_none()
        {
            return Err(invalid(format!("unknown kind {k}")));
        }
        if let Some(c) = &cadence
            && Cadence::parse(c).is_none()
        {
            return Err(invalid(format!("unknown cadence {c}")));
        }
        store.set_field_profile(field_id, kind.as_deref(), cadence.as_deref(), "you", None)?;
        Ok(())
    }

    /// The AI Engineer reads a dataset's fields (their ids and descriptions: catalog metadata only)
    /// and says what each measures and how often it changes. Your own corrections are kept.
    pub async fn field_profiles_classify(&self, dataset_id: &str) -> CmdResult<Classified> {
        let (cap, store) = self.gate().await?;
        self.ensure_crew(cap.user_id(), &store, false).await;
        let crew = self.research().crew.clone();
        if crew.name().starts_with("rules") {
            return Err(invalid("no AI provider is connected (Settings → AI & crew)"));
        }
        let page = store.dataset_page(dataset_id)?;
        let fields = dataset_fields(&page);
        let before = pw_auto::profiles::profiles(fields.iter(), &pw_auto::profiles::load_overrides(&store));
        let mut changed = 0;
        let mut judged = 0;
        // At most 300 fields, 50 at a time.
        for batch in fields.chunks(50).take(6) {
            let input: Vec<serde_json::Value> = batch
                .iter()
                .map(|f| {
                    json!({"id": f.id, "description": f.description, "type": f.kind,
                           "dataset": dataset_id, "category": f.category})
                })
                .collect();
            let answer = crew
                .profile_fields(&serde_json::Value::Array(input))
                .await
                .map_err(invalid)?;
            for (id, kind, cadence) in answer {
                let (Some(k), Some(c)) = (Kind::parse(&kind), Cadence::parse(&cadence)) else {
                    continue;
                };
                if !batch.iter().any(|f| f.id == id) {
                    continue;
                }
                judged += 1;
                if before.get(&id).is_some_and(|p| p.kind != k || p.cadence != c) {
                    changed += 1;
                }
                store.set_field_profile(&id, Some(k.as_str()), Some(c.as_str()), "ai", None)?;
            }
        }
        self.notify(
            "ai",
            "Dataset field review ready",
            format!("{dataset_id} · {judged} fields reviewed, {changed} differed from the rule-based profile."),
        );
        Ok(Classified {
            fields: judged,
            changed,
            by: crew.answered_by(),
        })
    }
}
