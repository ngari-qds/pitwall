//! "Ask your records" (roadmap 10.4): the places in your records that answer a question, found by
//! full-text search, and, when the crew may use AI, a short answer that cites them. The search
//! alone always works, offline and without a provider; an answer citing a source it was not given,
//! or a number the sources do not hold, is dropped.

use pw_store::Store;
use pw_store::recall::RecallHit;
use serde::Serialize;
use serde_json::json;

use crate::crew::Crew;

/// Sources an answer may draw on (the best matches).
pub const SOURCES_FOR_ANSWER: usize = 8;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    pub question: String,
    /// Best first; an answer's `[n]` is `hits[n - 1]`.
    pub hits: Vec<RecallHit>,
    /// The crew's answer, citing hits as `[n]`; `None` without AI or when it was rejected.
    pub answer: Option<String>,
    /// Who answered: `search` (the hits alone) or the crew member's provider and model.
    pub by: String,
}

fn date(ms: i64) -> String {
    pw_store::series::date_string(ms.div_euclid(86_400_000) as i32)
}

/// Searches your records for `question`; with `use_ai`, also asks the crew for a cited answer.
pub async fn ask(
    store: &Store,
    crew: &dyn Crew,
    question: &str,
    use_ai: bool,
    limit: u32,
) -> pw_store::Result<Answer> {
    let hits = store.recall(question, limit.max(1))?;
    let mut answer = None;
    let mut by = "search".to_string();
    if use_ai && !hits.is_empty() {
        let sources: Vec<_> = hits
            .iter()
            .take(SOURCES_FOR_ANSWER)
            .enumerate()
            .map(|(i, h)| {
                json!({
                    "n": i + 1,
                    "kind": h.kind,
                    "title": h.title,
                    "date": date(h.at),
                    "text": h.text,
                })
            })
            .collect();
        answer = crew
            .answer(&json!({ "question": question, "sources": sources }))
            .await;
        if answer.is_some() {
            by = crew.answered_by();
        }
    }
    Ok(Answer {
        question: question.to_string(),
        hits,
        answer,
        by,
    })
}
