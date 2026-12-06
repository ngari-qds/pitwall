//! Charters: what each agent is for and where its boundaries are.
//!
//! An agent is given an **assignment** (what exactly to achieve), **instructions** (what it may do,
//! what is out of scope, how good the work must be, when to stop, what to ask you first) and
//! **resources** (only the tools the system authorises). The model reasons and writes; the system
//! keeps state, permissions, tool calls, budgets and coordination. So a charter is enforced twice:
//! it is written into the agent's frozen system prompt, and the system applies what can be checked
//! (tools outside the role's set are never offered, budgets cap every run, answers are validated,
//! and nothing can submit).
//!
//! You can edit any role's charter; your version replaces the default for that role.

use std::collections::BTreeMap;

use pw_store::Store;
use serde::{Deserialize, Serialize};

use crate::prompts::CrewRole;

const META_KEY: &str = "ai.charters";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Charter {
    pub role: String,
    /// The assignment: what exactly needs to be achieved.
    pub goal: String,
    /// What the agent may do.
    pub allowed: Vec<String>,
    /// What it must not do.
    pub out_of_scope: Vec<String>,
    /// How good the work must be.
    pub quality_bar: Vec<String>,
    /// The tools it may use (only those its role offers are ever given).
    pub tools: Vec<String>,
    /// Who receives its work.
    pub hands_off_to: Vec<String>,
    /// The stopping point.
    pub stop_when: String,
    /// What it must leave to you.
    pub ask_before: Vec<String>,
    /// Input plus output tokens per run.
    pub budget_tokens: u64,
}

impl Default for Charter {
    fn default() -> Self {
        Self {
            role: String::new(),
            goal: String::new(),
            allowed: Vec::new(),
            out_of_scope: Vec::new(),
            quality_bar: Vec::new(),
            tools: Vec::new(),
            hands_off_to: Vec::new(),
            stop_when: String::new(),
            ask_before: Vec::new(),
            budget_tokens: 20_000,
        }
    }
}

fn v(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// Everything the crew must never do, whatever a charter says.
pub const NEVER: &[&str] = &[
    "submit an alpha (only you can, in the Queue's submit flow)",
    "spend simulations outside the campaign's budget or the quota reserve kept for your own work",
    "use regions, universes or neutralizations this account may not use",
    "invent field or operator names",
];

impl Charter {
    /// The default charter for a role.
    pub fn default_for(role: CrewRole) -> Self {
        let tools: Vec<String> = role.tools().into_iter().map(|t| t.name).collect();
        let base = Charter {
            role: role.as_str().into(),
            tools,
            budget_tokens: role.default_budget(),
            ..Charter::default()
        };
        match role {
            CrewRole::Strategist => Charter {
                goal: "Turn your request, or a recommendation when you leave it empty, into a mission plan of one to four campaigns this account can run.".into(),
                allowed: v(&[
                    "choose regions, delays and universes from what the account may use",
                    "choose data categories, the structure mix, the data strategy and the generator's sources",
                    "split the simulation budget between campaigns",
                ]),
                out_of_scope: v(&[
                    "simulating anything",
                    "cross-dataset campaigns over more than two data categories",
                    "alphas with more than two data fields",
                ]),
                quality_bar: v(&[
                    "every campaign's why cites numbers from the tools",
                    "prefer under-covered pyramids, less crowded data and verified lessons",
                    "respect what you asked for: regions, data, structures, turnover and the simulation total",
                ]),
                hands_off_to: v(&["principal"]),
                stop_when: "after one plan, and at most one revision when the Team Principal raises concerns".into(),
                ask_before: v(&["planning more simulations than you asked for"]),
                ..base
            },
            CrewRole::Engineer => Charter {
                goal: "Write new candidate expressions for a campaign, each with an economic rationale.".into(),
                allowed: v(&[
                    "use the campaign's data categories, fields and structure classes",
                    "use operators from the account's catalog",
                ]),
                out_of_scope: v(&[
                    "simulating or ranking candidates",
                    "more data fields than the campaign allows",
                    "repeating the archetype templates",
                    "unusual windows tuned to the data",
                ]),
                quality_bar: v(&[
                    "every expression compiles (check it with check_expression first)",
                    "a mechanism: who is on the other side of the trade and why the effect persists",
                    "the Scrutineer's last critiques are addressed",
                ]),
                hands_off_to: v(&["scrutineer"]),
                stop_when: "after the number of drafts asked for".into(),
                ..base
            },
            CrewRole::Scrutineer => Charter {
                goal: "Review every candidate before a simulation is spent on it.".into(),
                allowed: v(&[
                    "reject candidates with no plausible mechanism, mixed units, look-ahead, duplicated substance or broken structure rules",
                ]),
                out_of_scope: v(&["judging expected performance (the gates do that)", "rewriting candidates"]),
                quality_bar: v(&["one verdict per candidate, with a reason the Engineer can act on"]),
                hands_off_to: v(&["engineer"]),
                stop_when: "after one verdict per candidate".into(),
                ..base
            },
            CrewRole::Analyst => Charter {
                goal: "Propose at most three refinements for a candidate that passed the local gates.".into(),
                allowed: v(&[
                    "move a window to a neighbouring canonical value",
                    "change the neutralization within the region's list",
                    "change decay",
                    "flip the sign when the statistics show the signal works in reverse",
                ]),
                out_of_scope: v(&["adding fields or operators"]),
                quality_bar: v(&["a one-sentence diagnosis that cites the numbers"]),
                hands_off_to: v(&["engineer"]),
                stop_when: "after at most three refinements".into(),
                ..base
            },
            CrewRole::Scribe => Charter {
                goal: "Describe a shortlisted alpha: idea, data and operators.".into(),
                allowed: v(&["explain what the expression does from its fields and operators"]),
                out_of_scope: v(&["claims about performance"]),
                quality_bar: v(&["at least 100 characters together", "every field and operator named"]),
                stop_when: "after one description".into(),
                ..base
            },
            CrewRole::Librarian => Charter {
                goal: "State at most three lessons from a finished campaign worth carrying into later ones.".into(),
                allowed: v(&["generalise from the bandit's arms and the gate rejections"]),
                out_of_scope: v(&["lessons from fewer than eight tries"]),
                quality_bar: v(&["each lesson names its arm and quotes its numbers"]),
                hands_off_to: v(&["strategist"]),
                stop_when: "after at most three lessons".into(),
                ..base
            },
            CrewRole::Principal => Charter {
                goal: "Coordinate the crew: review plans against the boundaries, summarise outcomes, and decide what an autopilot does next or that it stops.".into(),
                allowed: v(&[
                    "approve a plan or send it back once with concerns",
                    "start the next mission within the autopilot's boundaries (regions, data, methods, budgets)",
                    "stop the autopilot with a reason",
                ]),
                out_of_scope: v(&["changing budgets or boundaries", "recommending a submission"]),
                quality_bar: v(&[
                    "decisions cite the numbers given",
                    "stop when the goal is met, the budget is spent, or progress has stalled",
                ]),
                hands_off_to: v(&["strategist", "you"]),
                stop_when: "after one decision per step".into(),
                ask_before: v(&["anything outside the autopilot's charter"]),
                ..base
            },
        }
    }

    /// The charter as the agent reads it in its system prompt.
    pub fn render(&self) -> String {
        let list = |items: &[String]| -> String {
            items
                .iter()
                .filter(|s| !s.trim().is_empty())
                .map(|s| format!("- {s}"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let mut out = String::from(
            "CHARTER (set by the researcher; the system enforces tools, budgets and boundaries)\n",
        );
        out.push_str(&format!("Assignment: {}\n", self.goal.trim()));
        if !self.allowed.is_empty() {
            out.push_str(&format!("You may:\n{}\n", list(&self.allowed)));
        }
        out.push_str(&format!(
            "Out of scope:\n{}\n",
            list(
                &self
                    .out_of_scope
                    .iter()
                    .cloned()
                    .chain(NEVER.iter().map(|s| s.to_string()))
                    .collect::<Vec<_>>()
            )
        ));
        if !self.quality_bar.is_empty() {
            out.push_str(&format!("Quality bar:\n{}\n", list(&self.quality_bar)));
        }
        if !self.hands_off_to.is_empty() {
            out.push_str(&format!("Your work goes to: {}\n", self.hands_off_to.join(", ")));
        }
        if !self.stop_when.trim().is_empty() {
            out.push_str(&format!("Stop: {}\n", self.stop_when.trim()));
        }
        if !self.ask_before.is_empty() {
            out.push_str(&format!("Leave to the researcher:\n{}\n", list(&self.ask_before)));
        }
        out
    }

    /// A short fingerprint of the charter, kept with every decision it shaped.
    pub fn version(&self) -> String {
        let text = self.render();
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in text.bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        format!("{h:016x}")[..8].to_string()
    }

    /// Problems that make it unusable; empty when fine.
    pub fn problems(&self) -> Vec<String> {
        let mut p = Vec::new();
        let Some(role) = CrewRole::ALL.iter().find(|r| r.as_str() == self.role) else {
            return vec![format!("unknown role {}", self.role)];
        };
        if self.goal.trim().is_empty() {
            p.push("the assignment is empty".into());
        }
        let offered: Vec<String> = role.tools().into_iter().map(|t| t.name).collect();
        for t in &self.tools {
            if !offered.contains(t) {
                p.push(format!("{t} is not a tool the {} may have", role.label()));
            }
        }
        if self.budget_tokens < 1_000 {
            p.push("the token budget is below 1,000".into());
        }
        p
    }
}

/// Every role's charter: yours where you edited one, the default otherwise.
pub fn charters(store: &Store) -> pw_store::Result<BTreeMap<String, Charter>> {
    let edited: BTreeMap<String, Charter> = store
        .meta(META_KEY)?
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    Ok(CrewRole::ALL
        .iter()
        .map(|r| {
            let c = edited
                .get(r.as_str())
                .cloned()
                .unwrap_or_else(|| Charter::default_for(*r));
            (r.as_str().to_string(), c)
        })
        .collect())
}

pub fn charter_for(store: &Store, role: CrewRole) -> Charter {
    charters(store)
        .ok()
        .and_then(|mut m| m.remove(role.as_str()))
        .unwrap_or_else(|| Charter::default_for(role))
}

/// Saves your version of a role's charter (`None` restores the default).
pub fn save_charter(store: &Store, role: &str, charter: Option<&Charter>) -> Result<(), String> {
    let mut edited: BTreeMap<String, Charter> = store
        .meta(META_KEY)
        .map_err(|e| e.to_string())?
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    match charter {
        Some(c) => {
            let mut c = c.clone();
            c.role = role.to_string();
            let problems = c.problems();
            if !problems.is_empty() {
                return Err(problems.join("; "));
            }
            edited.insert(role.to_string(), c);
        }
        None => {
            edited.remove(role);
        }
    }
    store
        .set_meta(META_KEY, &serde_json::to_string(&edited).unwrap_or_default())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_role_has_a_charter_with_boundaries() {
        for role in CrewRole::ALL {
            let c = Charter::default_for(role);
            assert!(c.problems().is_empty(), "{role:?}: {:?}", c.problems());
            let text = c.render();
            assert!(
                text.contains("Assignment:") && text.contains("Out of scope:"),
                "{text}"
            );
            assert!(
                text.contains("submit an alpha"),
                "the hard limits are always listed"
            );
            assert_eq!(c.version().len(), 8);
        }
        let mut c = Charter::default_for(CrewRole::Scribe);
        c.tools.push("search_fields".into());
        assert_eq!(c.problems().len(), 1, "a tool the role may not have");
        let mut edited = Charter::default_for(CrewRole::Engineer);
        edited.goal = "Only analyst data.".into();
        assert_ne!(
            edited.version(),
            Charter::default_for(CrewRole::Engineer).version()
        );
    }
}
