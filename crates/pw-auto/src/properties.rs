//! Editing your alphas' properties on BRAIN (roadmap 2.4 bulk edits and 2.5 the properties editor):
//! name, colour, description and tags, for one alpha or many at once. Each alpha is one `PATCH
//! /alphas/{id}`, paced lightly; the local mirror changes only once BRAIN accepted the change.

use std::time::Duration;

use pw_governor::Governor;
use pw_session::{SessionError, SessionManager};
use pw_store::alphas::{AlphaFilter, AlphaProperties};
use pw_store::{Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The most alphas one edit touches.
pub const MAX_EDITED: usize = 500;
/// The colours BRAIN offers.
pub const COLORS: [&str; 5] = ["RED", "YELLOW", "GREEN", "BLUE", "PURPLE"];

#[derive(Debug, thiserror::Error)]
pub enum EditError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Session(#[from] SessionError),
    #[error("{0}")]
    Invalid(String),
}

/// What to change. `None` leaves a property as it is; an empty name, colour or description clears
/// it. Tags are added and removed, so other tags on each alpha stay.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PropertyEdit {
    pub name: Option<String>,
    pub color: Option<String>,
    pub description: Option<String>,
    pub add_tags: Vec<String>,
    pub remove_tags: Vec<String>,
}

impl PropertyEdit {
    fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.color.is_none()
            && self.description.is_none()
            && self.add_tags.is_empty()
            && self.remove_tags.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditOutcome {
    pub alpha_id: String,
    pub ok: bool,
    /// Why BRAIN refused, or what was left out (a SuperAlpha's description).
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditReport {
    pub changed: usize,
    pub failed: usize,
    pub outcomes: Vec<EditOutcome>,
}

fn clean_tag(t: &str) -> Option<String> {
    let t = t.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// The PATCH body for one alpha and what the mirror records once BRAIN accepts it.
fn body_for(
    edit: &PropertyEdit,
    current_tags: &[String],
    regular: bool,
) -> (Value, AlphaProperties, Option<String>) {
    let mut body = Map::new();
    let mut props = AlphaProperties::default();
    let mut note = None;
    if let Some(n) = &edit.name {
        let n = n.trim();
        body.insert("name".into(), if n.is_empty() { Value::Null } else { json!(n) });
        props.name = Some(n.to_string());
    }
    if let Some(c) = &edit.color {
        let c = c.trim().to_ascii_uppercase();
        let none = c.is_empty() || c == "NONE";
        body.insert("color".into(), if none { Value::Null } else { json!(c) });
        props.color = Some(if none { String::new() } else { c });
    }
    if let Some(d) = &edit.description {
        if regular {
            let d = d.trim();
            body.insert(
                "regular".into(),
                json!({ "description": if d.is_empty() { Value::Null } else { json!(d) } }),
            );
            props.description = Some(d.to_string());
        } else {
            note = Some("a SuperAlpha's description is set on BRAIN's site".into());
        }
    }
    if !edit.add_tags.is_empty() || !edit.remove_tags.is_empty() {
        let remove: Vec<String> = edit.remove_tags.iter().filter_map(|t| clean_tag(t)).collect();
        let mut tags: Vec<String> = current_tags
            .iter()
            .filter(|t| !remove.contains(t))
            .cloned()
            .collect();
        for t in edit.add_tags.iter().filter_map(|t| clean_tag(t)) {
            if !tags.contains(&t) {
                tags.push(t);
            }
        }
        body.insert("tags".into(), json!(tags));
        props.tags = Some(tags);
    }
    (Value::Object(body), props, note)
}

/// Applies `edit` to each alpha on BRAIN, then to the mirror. One refusal does not stop the rest.
pub async fn edit_properties(
    session: &SessionManager,
    store: &Store,
    governor: Option<&Governor>,
    ids: &[String],
    edit: &PropertyEdit,
) -> Result<EditReport, EditError> {
    if edit.is_empty() {
        return Err(EditError::Invalid("nothing to change".into()));
    }
    if let Some(c) = &edit.color {
        let c = c.trim().to_ascii_uppercase();
        if !c.is_empty() && c != "NONE" && !COLORS.contains(&c.as_str()) {
            return Err(EditError::Invalid(format!(
                "colour {c} is not one of {}",
                COLORS.join(", ")
            )));
        }
    }
    let mut ids: Vec<String> = ids
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    ids.sort();
    ids.dedup();
    if ids.is_empty() || ids.len() > MAX_EDITED {
        return Err(EditError::Invalid(format!(
            "edit one to {MAX_EDITED} alphas at a time ({} given)",
            ids.len()
        )));
    }
    let rows = store.alphas(&AlphaFilter {
        ids: Some(ids.clone()),
        limit: Some(MAX_EDITED as u32),
        ..AlphaFilter::default()
    })?;
    let mut report = EditReport {
        changed: 0,
        failed: 0,
        outcomes: Vec::with_capacity(ids.len()),
    };
    for id in &ids {
        let Some(row) = rows.iter().find(|r| &r.alpha_id == id) else {
            report.failed += 1;
            report.outcomes.push(EditOutcome {
                alpha_id: id.clone(),
                ok: false,
                note: Some("not in the warehouse; fetch it first".into()),
            });
            continue;
        };
        let regular = row
            .kind
            .as_deref()
            .is_none_or(|k| k.eq_ignore_ascii_case("REGULAR"));
        let (body, props, note) = body_for(edit, &row.tags, regular);
        if body.as_object().is_some_and(Map::is_empty) {
            report.outcomes.push(EditOutcome {
                alpha_id: id.clone(),
                ok: false,
                note,
            });
            report.failed += 1;
            continue;
        }
        if let Some(g) = governor {
            g.pace().await;
        }
        let result = session
            .run(|c| {
                let id = id.clone();
                let body = body.clone();
                async move { c.set_properties(&id, &body).await }
            })
            .await;
        if governor.is_none() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        match result {
            Ok(_) => {
                store.apply_alpha_properties(id, &props)?;
                report.changed += 1;
                report.outcomes.push(EditOutcome {
                    alpha_id: id.clone(),
                    ok: true,
                    note,
                });
            }
            Err(SessionError::Locked(s)) => return Err(SessionError::Locked(s).into()),
            Err(e) => {
                report.failed += 1;
                report.outcomes.push(EditOutcome {
                    alpha_id: id.clone(),
                    ok: false,
                    note: Some(e.to_string()),
                });
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_added_and_removed_keeping_the_rest() {
        let edit = PropertyEdit {
            add_tags: vec!["momentum".into(), " ".into(), "keep".into()],
            remove_tags: vec!["old".into()],
            ..PropertyEdit::default()
        };
        let (body, props, _) = body_for(&edit, &["old".into(), "keep".into(), "pitwall_ab12".into()], true);
        assert_eq!(body, json!({"tags": ["keep", "pitwall_ab12", "momentum"]}));
        assert_eq!(props.tags.unwrap().len(), 3);
    }

    #[test]
    fn empty_values_clear_and_superalphas_keep_their_description() {
        let edit = PropertyEdit {
            name: Some(" ".into()),
            color: Some("none".into()),
            description: Some("idea".into()),
            ..PropertyEdit::default()
        };
        let (body, _, note) = body_for(&edit, &[], true);
        assert_eq!(
            body,
            json!({"name": null, "color": null, "regular": {"description": "idea"}})
        );
        assert!(note.is_none());
        let (body, _, note) = body_for(&edit, &[], false);
        assert!(body.get("regular").is_none());
        assert!(note.is_some());
    }
}
