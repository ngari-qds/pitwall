//! A read model over the trial ledger. Historical families do not change trial filing.

use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::Value;

use crate::{Result, Store};

const TRIALS: &str = "WITH trials AS (
    SELECT t.id, t.alpha_id, t.origin, t.state, t.request_hash, t.settings_json, t.error_json,
           t.created_at, t.updated_at, e.source_text, e.family_hash, e.fields_json,
           m.sharpe, m.fitness, os.sharpe AS os_sharpe, t.parent_trial_id,
           c.spec_version, c.stage, c.reject_gate,
           COALESCE(t.hypothesis_id, tf.hypothesis_id) AS hypothesis_id,
           h.title AS hypothesis, tc.campaign_name AS campaign,
           json_extract(t.capsule_json, '$.label') AS label,
           CASE WHEN tc.campaign_id IS NOT NULL THEN 'campaign:' || tc.campaign_id
                WHEN json_extract(t.capsule_json, '$.experimentId') IS NOT NULL
                THEN 'batch:' || json_extract(t.capsule_json, '$.experimentId')
                ELSE 'family:' || json_array(e.family_hash, t.origin,
                    json_extract(t.settings_json, '$.instrumentType'), json_extract(t.settings_json, '$.region'),
                    json_extract(t.settings_json, '$.delay'), json_extract(t.settings_json, '$.universe')) END AS experiment
    FROM trial t JOIN expression e ON e.id = t.expression_id
    LEFT JOIN trial_filing tf ON tf.trial_id = t.id
    LEFT JOIN hypothesis h ON h.id = COALESCE(t.hypothesis_id, tf.hypothesis_id)
    LEFT JOIN trial_campaign tc ON tc.trial_id = t.id
    LEFT JOIN candidate c ON c.id = tc.candidate_id
    LEFT JOIN alpha_metric m ON m.alpha_id = t.alpha_id AND m.period = 'is'
    LEFT JOIN alpha_metric os ON os.alpha_id = t.alpha_id AND os.period = 'os'
)";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExperimentSummary {
    pub id: String,
    pub title: String,
    pub attempts: u32,
    pub done: u32,
    pub failed: u32,
    pub unique_requests: u32,
    pub families: u32,
    pub best_is_sharpe: Option<f64>,
    pub updated_at: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlphaFamilyScore {
    pub example_trial: String,
    pub expression: String,
    pub scope: String,
    pub attempts: u32,
    pub unique_requests: u32,
    pub completed: u32,
    pub os_samples: u32,
    pub positive_os: u32,
    pub median_os_sharpe: Option<f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExperimentTrial {
    pub id: String,
    pub alpha_id: Option<String>,
    pub expression: String,
    pub settings: Value,
    pub fields: Value,
    pub state: String,
    pub origin: String,
    pub hypothesis: Option<String>,
    pub parent_trial_id: Option<String>,
    pub spec_version: Option<u32>,
    pub stage: Option<String>,
    pub reject_gate: Option<String>,
    pub is_sharpe: Option<f64>,
    pub os_sharpe: Option<f64>,
    pub fitness: Option<f64>,
    pub error: Option<Value>,
    pub updated_at: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExperimentView {
    pub summary: ExperimentSummary,
    pub trials: Vec<ExperimentTrial>,
    pub feedback: Option<String>,
}

const SUMMARY: &str = "experiment, COALESCE(MAX(campaign), MAX(hypothesis), MAX(label), MIN(source_text)),
    COUNT(*), SUM(state = 'done'), SUM(state = 'failed'), COUNT(DISTINCT request_hash),
    COUNT(DISTINCT family_hash), MAX(sharpe), MAX(updated_at)";

fn summary(r: &rusqlite::Row<'_>) -> rusqlite::Result<ExperimentSummary> {
    Ok(ExperimentSummary {
        id: r.get(0)?, title: r.get(1)?, attempts: r.get(2)?, done: r.get(3)?, failed: r.get(4)?,
        unique_requests: r.get(5)?, families: r.get(6)?, best_is_sharpe: r.get(7)?, updated_at: r.get(8)?,
    })
}

impl Store {
    pub fn alpha_family_scores(&self) -> Result<Vec<AlphaFamilyScore>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!("{TRIALS}, scoped AS (
            SELECT *, json_array(COALESCE(json_extract(settings_json, '$.instrumentType'), 'EQUITY'),
                json_extract(settings_json, '$.region'), json_extract(settings_json, '$.delay'),
                json_extract(settings_json, '$.universe')) AS scope
            FROM trials WHERE family_hash IS NOT NULL AND family_hash <> ''
        ), rollup AS (
            SELECT family_hash, scope, MIN(id) AS example, COUNT(*) AS attempts,
                COUNT(DISTINCT request_hash) AS requests, SUM(state='done') AS completed
            FROM scoped GROUP BY family_hash, scope
        ), observed AS (
            SELECT DISTINCT family_hash, scope, alpha_id, os_sharpe FROM scoped
            WHERE state='done' AND alpha_id IS NOT NULL AND os_sharpe IS NOT NULL
        ), ranked AS (
            SELECT *, ROW_NUMBER() OVER (PARTITION BY family_hash, scope ORDER BY os_sharpe, alpha_id) AS position,
                COUNT(*) OVER (PARTITION BY family_hash, scope) AS n FROM observed
        ), evidence AS (
            SELECT family_hash, scope, COUNT(*) AS samples, SUM(os_sharpe > 0) AS positive,
                AVG(CASE WHEN position BETWEEN (n+1)/2 AND (n+2)/2 THEN os_sharpe END) AS median
            FROM ranked GROUP BY family_hash, scope
        )
        SELECT r.example, sample.source_text, r.scope, r.attempts, r.requests, r.completed,
            COALESCE(e.samples,0), COALESCE(e.positive,0), e.median
        FROM rollup r JOIN scoped sample ON sample.id=r.example
        LEFT JOIN evidence e ON e.family_hash=r.family_hash AND e.scope=r.scope
        ORDER BY r.completed DESC, r.example"))?;
        Ok(stmt.query_map([], |row| Ok(AlphaFamilyScore {
            example_trial: row.get(0)?, expression: row.get(1)?, scope: row.get(2)?,
            attempts: row.get(3)?, unique_requests: row.get(4)?, completed: row.get(5)?,
            os_samples: row.get(6)?, positive_os: row.get(7)?, median_os_sharpe: row.get(8)?,
        }))?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn unfiled_experiments(&self, limit: u32) -> Result<Vec<ExperimentSummary>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!("{TRIALS} SELECT {SUMMARY} FROM trials
            WHERE hypothesis_id IS NULL AND campaign IS NULL GROUP BY experiment
            ORDER BY COUNT(*) DESC, MAX(updated_at) DESC, experiment LIMIT ?1"))?;
        Ok(stmt.query_map([limit.clamp(1, 200)], summary)?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_experiment_feedback(&self, id: &str, feedback: &str) -> Result<()> {
        let feedback = feedback.trim();
        if feedback.chars().count() > 1_000 {
            return Err(crate::StoreError::Invalid("Use at most 1,000 characters for feedback".into()));
        }
        let view = self.experiment(id)?.ok_or_else(|| crate::StoreError::Invalid("Experiment not found".into()))?;
        self.set_meta(&format!("experiment.feedback.{}", view.summary.id), feedback)
    }

    pub fn experiment(&self, reference: &str) -> Result<Option<ExperimentView>> {
        let conn = self.read();
        let Some(id) = conn.query_row(&format!("{TRIALS} SELECT experiment FROM trials
            WHERE experiment = ?1 OR id = ?1 OR alpha_id = ?1
            ORDER BY (id = ?1) DESC, updated_at DESC, id LIMIT 1"), [reference], |r| r.get::<_, String>(0)).optional()?
        else { return Ok(None) };
        let summary = conn.query_row(&format!("{TRIALS} SELECT {SUMMARY} FROM trials
            WHERE experiment = ?1 GROUP BY experiment"), [&id], summary)?;
        let mut stmt = conn.prepare(&format!("{TRIALS} SELECT id, alpha_id, source_text, settings_json,
            fields_json, state, origin, hypothesis, sharpe, os_sharpe, fitness, error_json, updated_at,
            parent_trial_id, spec_version, stage, reject_gate FROM trials
            WHERE experiment = ?1 ORDER BY (id = ?2 OR alpha_id = ?2) DESC, sharpe DESC NULLS LAST, created_at DESC, id LIMIT 100"))?;
        let trials = stmt.query_map(params![id, reference], |r| {
            let settings: String = r.get(3)?;
            let fields: String = r.get(4)?;
            let error: Option<String> = r.get(11)?;
            Ok(ExperimentTrial {
                id: r.get(0)?, alpha_id: r.get(1)?, expression: r.get(2)?,
                settings: serde_json::from_str(&settings).unwrap_or_default(),
                fields: serde_json::from_str(&fields).unwrap_or_default(),
                state: r.get(5)?, origin: r.get(6)?, hypothesis: r.get(7)?,
                is_sharpe: r.get(8)?, os_sharpe: r.get(9)?, fitness: r.get(10)?,
                error: error.and_then(|e| serde_json::from_str(&e).ok()), updated_at: r.get(12)?,
                parent_trial_id: r.get(13)?, spec_version: r.get(14)?, stage: r.get(15)?, reject_gate: r.get(16)?,
            })
        })?.collect::<rusqlite::Result<_>>()?;
        let feedback = conn.query_row(
            "SELECT value FROM meta WHERE key = ?1",
            [format!("experiment.feedback.{}", summary.id)],
            |row| row.get(0),
        ).optional()?;
        Ok(Some(ExperimentView { summary, trials, feedback }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{NewExpression, NewTrial, Origin, TrialKind};
    use serde_json::json;

    #[test]
    fn shared_batches_and_legacy_families_stay_separate_and_open_from_a_trial() {
        let store = Store::open_in_memory().unwrap();
        let expression_id = store.intern_expression(&NewExpression {
            canonical_hash: "rank-close".into(),
            family_hash: "price-family".into(),
            canonical_text: "rank(close)".into(),
            source_text: "rank(close)".into(),
            fields: vec!["close".into()],
            ..NewExpression::default()
        }).unwrap();
        let mut trial = NewTrial {
            hypothesis_id: None,
            expression_id,
            settings_json: json!({"region":"USA", "universe":"TOP3000", "decay":0}).to_string(),
            request_hash: "same-request".into(),
            kind: TrialKind::Selection,
            origin: Origin::Human,
            parent_trial_id: None,
            negation_of: None,
            capsule: json!({"experimentId":"one", "label":"Window sweep"}),
        };
        let first = store.record_trial(&trial).unwrap();
        store.record_trial(&trial).unwrap();
        trial.capsule = json!({});
        let legacy = store.record_trial(&trial).unwrap();

        let groups = store.unfiled_experiments(10).unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].attempts, 2);
        assert_eq!(groups[0].unique_requests, 1);
        let view = store.experiment(&first).unwrap().unwrap();
        assert_eq!(view.summary.title, "Window sweep");
        assert_eq!(view.trials[0].id, first);
        assert!(store.experiment(&legacy).unwrap().unwrap().summary.id.starts_with("family:"));
        let scores = store.alpha_family_scores().unwrap();
        assert_eq!(scores.len(), 1);
        assert_eq!((scores[0].attempts, scores[0].unique_requests, scores[0].os_samples), (3, 1, 0));
    }
}
