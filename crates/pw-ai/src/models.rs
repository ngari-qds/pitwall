//! Choosing models at run time. No model ID is written in code or config: you map the **deep** and
//! **fast** tiers to listed models in Settings, and until you do, Pitwall picks the newest model of
//! the most capable family that supports structured outputs.

use serde::{Deserialize, Serialize};

use crate::types::ModelInfo;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    /// Planning, critique, refinement: the hardest reasoning.
    Deep,
    /// Drafting and summaries.
    Fast,
}

impl Tier {
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::Deep => "deep",
            Tier::Fast => "fast",
        }
    }
}

/// Family words in order of capability, matched against listed model IDs.
const FAMILIES: [&str; 3] = ["opus", "sonnet", "haiku"];

/// The model to use when you have not chosen one: `chosen` if it is listed, else the first of
/// [`ranked`].
pub fn pick<'a>(models: &'a [ModelInfo], chosen: Option<&str>) -> Option<&'a ModelInfo> {
    if let Some(id) = chosen
        && let Some(m) = models.iter().find(|m| m.id == id)
    {
        return Some(m);
    }
    ranked(models).into_iter().next()
}

/// The model for fast work when you have not chosen one: `chosen` if it is listed, else the
/// quickest capable model the list shows (a name that says it is quick: flash, mini, haiku, lite,
/// turbo, nano, fast, small, instant, air; else the smallest size named from 7B up to 72B), keeping
/// structured outputs when the deep model has them, the newest first; else the deep model.
pub fn pick_fast<'a>(models: &'a [ModelInfo], chosen: Option<&str>, deep: &'a ModelInfo) -> &'a ModelInfo {
    if let Some(id) = chosen
        && let Some(m) = models.iter().find(|m| m.id == id)
    {
        return m;
    }
    let mut best: Option<(&ModelInfo, (u8, u64))> = None;
    for m in models {
        if deep.structured_outputs() && !m.structured_outputs() {
            continue;
        }
        let Some(rank) = quickness(m) else { continue };
        let better = match &best {
            None => true,
            Some((b, r)) => rank < *r || (rank == *r && m.created_at > b.created_at),
        };
        if better {
            best = Some((m, rank));
        }
    }
    best.map_or(deep, |(m, _)| m)
}

/// The models a quick request may use, quickest first (as [`pick_fast`] ranks them, the newest
/// first among equals); large ones and ones too small to follow instructions are left out.
pub fn quickest(models: &[ModelInfo]) -> Vec<&ModelInfo> {
    let mut v: Vec<(&ModelInfo, (u8, u64))> = models
        .iter()
        .filter_map(|m| quickness(m).map(|r| (m, r)))
        .collect();
    v.sort_by(|(a, ra), (b, rb)| ra.cmp(rb).then_with(|| b.created_at.cmp(&a.created_at)));
    v.into_iter().map(|(m, _)| m).collect()
}

/// How quick a model's name says it is: (0, size) for a name that says so, (1, size) for a
/// mid-size model, `None` for a large one or one too small to follow instructions (under 7B).
fn quickness(m: &ModelInfo) -> Option<(u8, u64)> {
    let lower = m.id.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    let words: Vec<&str> = name.split(['-', '_', ':', ' ', '.']).collect();
    // Sizes named in billions (`8b`, `70b`) or trillions (`1t`); an MoE's active size (`a52b`)
    // is not its size.
    let size = words
        .iter()
        .filter_map(|w| {
            let (n, unit) = w.split_at(w.len().saturating_sub(1));
            // An effective size (`e4b`: about 4B parameters at work) is the size that matters.
            let n = n.strip_prefix('e').unwrap_or(n);
            let n: f64 = n.parse().ok()?;
            match unit {
                "b" => Some(n),
                "t" => Some(n * 1000.0),
                _ => None,
            }
        })
        .fold(None, |acc: Option<f64>, x| Some(acc.map_or(x, |a| a.max(x))));
    if size.is_some_and(|s| s < 7.0) {
        return None;
    }
    let size_rank = size.map_or(50, |s| s.round() as u64);
    let quick = words.iter().any(|w| {
        [
            "flash",
            "mini",
            "haiku",
            "lite",
            "turbo",
            "nano",
            "fast",
            "small",
            "instant",
            "air",
            "lightning",
            "bolt",
        ]
        .contains(w)
    });
    // A reasoning model writes a long chain of thought before every answer: a minute where a
    // button wants seconds. It is quick only when nothing else is.
    let reasons = words
        .iter()
        .any(|w| ["reasoning", "reasoner", "thinking", "think", "r1", "qwq"].contains(w));
    if quick && !reasons {
        Some((0, size_rank))
    } else if size.is_some_and(|s| s <= 72.0) && !reasons {
        Some((1, size_rank))
    } else if quick || size.is_some_and(|s| s <= 72.0) {
        Some((2, size_rank))
    } else {
        None
    }
}

/// Every listed model, the one Pitwall would use first: the newest of the most capable family
/// that supports structured outputs, then the newest that supports them, then the rest. A list
/// without dates (Gemini, DeepSeek) is ordered by what the names and limits say instead: the
/// larger output limit, a stable release before a preview, the higher version, then a larger
/// size before a smaller one (pro before flash before lite).
pub fn ranked(models: &[ModelInfo]) -> Vec<&ModelInfo> {
    let family = |m: &ModelInfo| {
        FAMILIES
            .iter()
            .position(|f| m.id.contains(f))
            .map_or(0, |i| FAMILIES.len() - i)
    };
    let mut out: Vec<&ModelInfo> = models.iter().collect();
    out.sort_by(|a, b| {
        b.structured_outputs()
            .cmp(&a.structured_outputs())
            .then_with(|| family(b).cmp(&family(a)))
            .then_with(|| b.created_at.cmp(&a.created_at))
            .then_with(|| undated(b).cmp(&undated(a)))
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// What a model's name and limits say about it, for lists without dates.
fn undated(m: &ModelInfo) -> (u64, bool, (u32, u32), u8) {
    let lower = m.id.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    let words: Vec<&str> = name.split(['-', '_', ':', ' ']).collect();
    let stable = !words
        .iter()
        .any(|w| ["preview", "exp", "experimental", "beta", "alpha"].contains(w));
    let version = words
        .iter()
        .find_map(|w| {
            let (major, minor) = w.split_once('.').unwrap_or((w, "0"));
            Some((major.parse::<u32>().ok()?, minor.parse::<u32>().ok()?))
        })
        .unwrap_or((0, 0));
    let size = if words
        .iter()
        .any(|w| ["lite", "nano", "tiny", "micro"].contains(w))
    {
        0
    } else if words
        .iter()
        .any(|w| ["flash", "mini", "small", "haiku", "fast"].contains(w))
    {
        1
    } else if words
        .iter()
        .any(|w| ["pro", "ultra", "large", "max", "opus", "plus"].contains(w))
    {
        3
    } else {
        2
    };
    (m.max_tokens.unwrap_or(0), stable, version, size)
}

/// The vendor behind a model id, read from its name (`claude` → anthropic, `gpt` → openai,
/// `gemini` → google, `llama` → meta…) and else from the aggregator's `vendor/model` prefix.
pub fn vendor(id: &str) -> String {
    const WORDS: [(&str, &str); 11] = [
        ("claude", "anthropic"),
        ("gpt", "openai"),
        ("gemini", "google"),
        ("gemma", "google"),
        ("llama", "meta"),
        ("deepseek", "deepseek"),
        ("mistral", "mistral"),
        ("mixtral", "mistral"),
        ("qwen", "qwen"),
        ("grok", "xai"),
        ("kimi", "moonshot"),
    ];
    let lower = id.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    if let Some((_, v)) = WORDS.iter().find(|(w, _)| name.contains(w)) {
        return (*v).to_string();
    }
    match lower.split_once('/') {
        Some((v, _)) if v != "accounts" => v.to_string(),
        _ => name.to_string(),
    }
}

/// A model from another vendor than `avoid` (for a second opinion), chosen like [`pick`].
pub fn pick_other_vendor<'a>(models: &'a [ModelInfo], avoid: &str) -> Option<&'a ModelInfo> {
    let others: Vec<ModelInfo> = models
        .iter()
        .filter(|m| vendor(&m.id) != avoid)
        .cloned()
        .collect();
    let chosen = pick(&others, None)?.id.clone();
    models.iter().find(|m| m.id == chosen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fast_model_is_a_quick_one_not_the_deep_one() {
        let m = |id: &str, created: &str| ModelInfo {
            id: id.into(),
            display_name: id.into(),
            created_at: Some(created.into()),
            max_input_tokens: None,
            max_tokens: None,
            capabilities: serde_json::json!({}),
        };
        let list = vec![
            m("nvidia/llama-3.1-nemotron-ultra-253b-v1", "2026-05-01"),
            m("nvidia/nemotron-3-nano-omni-30b-a3b-reasoning", "2026-11-01"),
            m("nvidia/nemotron-3.5-lightning-30b-a3b", "2026-07-01"),
            m("nvidia/nemotron-3.5-bolt-e4b", "2026-12-01"),
            m("mistralai/mistral-large-4-1t-a52b", "2026-09-01"),
            m("deepseek-ai/deepseek-v4.1-flash", "2026-08-01"),
            m("z-ai/glm-5.3-flash", "2026-10-01"),
            m("mistralai/mistral-7b-instruct-v0.3", "2025-01-01"),
            m("meta/llama-3.2-3b-instruct", "2025-01-01"),
            m("nvidia/llama-3.1-nemotron-70b-instruct", "2025-06-01"),
        ];
        let deep = &list[4];
        assert_eq!(
            pick_fast(&list, None, deep).id,
            "nvidia/nemotron-3.5-lightning-30b-a3b",
            "the smallest quick one, not a reasoning one"
        );
        assert_eq!(
            pick_fast(&list, Some("nvidia/llama-3.1-nemotron-70b-instruct"), deep).id,
            "nvidia/llama-3.1-nemotron-70b-instruct"
        );
        let no_quick = vec![list[0].clone(), list[9].clone(), list[8].clone()];
        assert_eq!(
            pick_fast(&no_quick, None, &no_quick[0]).id,
            "nvidia/llama-3.1-nemotron-70b-instruct",
            "mid-size, not too small"
        );
        let only_reasoning = vec![list[0].clone(), list[1].clone()];
        assert_eq!(
            pick_fast(&only_reasoning, None, &only_reasoning[0]).id,
            list[1].id,
            "a reasoning model when nothing else is quick"
        );
        let order: Vec<&str> = quickest(&list).iter().map(|m| m.id.as_str()).collect();
        assert_eq!(
            order,
            [
                "nvidia/nemotron-3.5-lightning-30b-a3b",
                "z-ai/glm-5.3-flash",
                "deepseek-ai/deepseek-v4.1-flash",
                "mistralai/mistral-7b-instruct-v0.3",
                "nvidia/llama-3.1-nemotron-70b-instruct",
                "nvidia/nemotron-3-nano-omni-30b-a3b-reasoning",
            ],
            "quick names, then mid-size, then reasoning; never the large ones"
        );
        let only_big = vec![list[0].clone()];
        assert_eq!(pick_fast(&only_big, None, &only_big[0]).id, only_big[0].id);
        let claude = vec![
            m("claude-opus-x", "2026-01-01"),
            m("claude-haiku-x", "2026-01-01"),
        ];
        assert_eq!(pick_fast(&claude, None, &claude[0]).id, "claude-haiku-x");
    }
    use serde_json::json;

    #[test]
    fn vendors_are_read_from_names_and_prefixes() {
        assert_eq!(vendor("anthropic/claude-sonnet"), "anthropic");
        assert_eq!(vendor("meta-llama/Llama-3.3-70B-Instruct"), "meta");
        assert_eq!(vendor("deepseek-ai/DeepSeek-R1"), "deepseek");
        assert_eq!(vendor("accounts/fireworks/models/qwen3-235b"), "qwen");
        assert_eq!(vendor("gpt-4.1"), "openai");
        assert_eq!(vendor("acme/house-model"), "acme");
    }

    fn m(id: &str, created: &str, structured: bool) -> ModelInfo {
        ModelInfo {
            id: id.into(),
            display_name: id.into(),
            created_at: Some(created.into()),
            max_input_tokens: None,
            max_tokens: None,
            capabilities: json!({"structured_outputs": {"supported": structured}}),
        }
    }

    #[test]
    fn a_second_opinion_comes_from_another_vendor() {
        let listed = vec![
            m("anthropic/claude-sonnet", "2026-05-01", true),
            m("openai/gpt-5", "2026-06-01", true),
            m("google/gemini-3-pro", "2026-04-01", true),
        ];
        let other = pick_other_vendor(&listed, "openai").unwrap();
        assert_ne!(vendor(&other.id), "openai");
        assert!(pick_other_vendor(&listed[..1], "anthropic").is_none());
    }

    #[test]
    fn picks_the_newest_capable_model_unless_you_chose() {
        let models = vec![
            m("vendor-sonnet-b", "2026-09-01T00:00:00Z", true),
            m("vendor-opus-a", "2026-01-01T00:00:00Z", true),
            m("vendor-opus-b", "2026-08-01T00:00:00Z", true),
            m("vendor-opus-c", "2026-10-01T00:00:00Z", false),
        ];
        assert_eq!(pick(&models, None).unwrap().id, "vendor-opus-b");
        assert_eq!(
            pick(&models, Some("vendor-sonnet-b")).unwrap().id,
            "vendor-sonnet-b"
        );
        assert_eq!(pick(&models, Some("gone")).unwrap().id, "vendor-opus-b");
        let local = vec![m("llama-x", "2026-01-01T00:00:00Z", true)];
        assert_eq!(pick(&local, None).unwrap().id, "llama-x");
        assert!(pick(&[], None).is_none());
    }
}
