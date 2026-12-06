//! Prompts for the SPC competition: a written thesis an LLM turns into a long/short portfolio of
//! global equities, run daily and scored on its PnL. Pitwall helps write them without repeating
//! itself, runs them with your AI Engineer, checks each output the way the competition validates it,
//! and counts what all your prompts cover against its rules, so you submit by hand what is ready.
//!
//! What the competition asks (its FAQ): valid JSON, an array of objects with `company_name`,
//! `ticker`, `isin`, `mic`, `confidence_score` (-1 to 1: positive long, negative short, 0 none),
//! `investment_horizon` (trading days until the thesis plays out, tied to something concrete) and
//! `return_prediction` (the move expected over that horizon, positive: the direction is the sign of
//! the confidence); ISIN and MIC structurally correct; within 32k tokens; about 50 equities a prompt;
//! across prompts at least 500 different instruments, at least 5 of 14 segments (3 regions and 11
//! sectors; a prompt counts for a segment when 10% of its instruments are in it), no instrument in
//! more than 20 prompts; at most 50 active prompts and 50 new prompts a day.

use std::collections::{BTreeMap, HashMap, HashSet};

use pw_store::Store;
use pw_store::spc_prompts::{SpcInstrument, SpcPrompt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const REGIONS: [&str; 3] = ["Americas", "EMEA", "APAC"];
pub const SECTORS: [&str; 11] = [
    "Information Technology",
    "Health Care",
    "Financials",
    "Consumer Discretionary",
    "Communication Services",
    "Industrials",
    "Consumer Staples",
    "Energy",
    "Materials",
    "Utilities",
    "Real Estate",
];
pub const FREQUENCIES: [&str; 4] = ["Daily", "Weekly", "Monthly", "Quarterly"];
/// The model families the competition's form lists.
pub const MODELS: [&str; 10] = [
    "Claude", "GPT", "Gemini", "DeepSeek", "Kimi", "Qwen3", "GLM", "Llama", "Minimax", "Mistral",
];

pub const TEXT_LIMIT: usize = 10_000;
pub const TARGET_INSTRUMENTS: usize = 500;
pub const TARGET_SEGMENTS: usize = 5;
pub const MAX_PROMPTS_PER_INSTRUMENT: usize = 20;
pub const MAX_ACTIVE: usize = 50;
pub const MAX_PER_DAY: usize = 50;
/// A prompt counts for a segment when this share of its instruments is in it.
pub const SEGMENT_SHARE: f64 = 0.10;

/// One position of an output, as the competition takes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub company_name: String,
    pub ticker: String,
    pub isin: String,
    pub mic: String,
    pub confidence_score: f64,
    pub investment_horizon: i64,
    pub return_prediction: f64,
}

/// An output checked as the competition validates it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Checked {
    /// The positions that could be read.
    pub positions: Vec<Position>,
    /// The output as the competition wants it pasted: a JSON array, nothing around it.
    pub json: String,
    /// What makes it fail validation. Empty: it passes.
    pub problems: Vec<String>,
    /// What passes but weakens it (horizons all alike, far from 50 names).
    pub warnings: Vec<String>,
    /// Instruments per region, by the exchange (MIC) or the ISIN's country.
    pub regions: BTreeMap<String, usize>,
    /// Each position's GICS sector by ISIN, where the output gave one (`gics_sector`). It is kept
    /// out of `json`: the competition's format has no such field.
    pub sectors: BTreeMap<String, String>,
}

/// How unevenly a list's conviction sits: 0 when the long and short confidence add up the same,
/// 1 when it is all on one side.
pub fn side_balance(positions: &[Position]) -> f64 {
    let long: f64 = positions.iter().map(|p| p.confidence_score.max(0.0)).sum();
    let short: f64 = positions.iter().map(|p| (-p.confidence_score).max(0.0)).sum();
    if long + short <= 0.0 {
        return 0.0;
    }
    (long - short).abs() / (long + short)
}

/// How much of a run repeats the previous one: the instruments both hold on the same side, over
/// the larger list. BRAIN marks prompts whose output varies a lot between runs as unstable.
pub fn stability(previous: &str, now: &Checked) -> Option<f64> {
    let before = check_output(previous).positions;
    if before.is_empty() || now.positions.is_empty() {
        return None;
    }
    let side: HashMap<&str, bool> = before
        .iter()
        .map(|p| (p.isin.as_str(), p.confidence_score > 0.0))
        .collect();
    let same = now
        .positions
        .iter()
        .filter(|p| side.get(p.isin.as_str()) == Some(&(p.confidence_score > 0.0)))
        .count();
    Some(same as f64 / before.len().max(now.positions.len()) as f64)
}

/// The warning a run gets when it repeats too little of the previous one.
pub fn stability_warning(s: f64) -> Option<String> {
    (s < 0.5).then(|| {
        format!(
            "only {:.0}% of the names match the last run on the same side: BRAIN marks prompts whose output changes a lot between runs as Unstable Output; name the universe exactly, write every threshold as a number and ask for the most reproducible setting",
            s * 100.0
        )
    })
}

/// Today's date (UTC), as the competition's model would know it.
pub fn today() -> String {
    chrono::Utc::now().format("%Y-%m-%d").to_string()
}

/// One of the eleven sectors, in any letter case (`information technology`), or `None`.
pub fn sector_named(s: &str) -> Option<&'static str> {
    let s = s.trim();
    SECTORS.iter().copied().find(|x| x.eq_ignore_ascii_case(s))
}

/// The JSON array in a model's answer: as it is, inside a code fence, or under one key of an
/// object (`{"positions": […]}`).
fn array_in(text: &str) -> Option<Vec<Value>> {
    let t = text.trim();
    let t = t
        .strip_prefix("```json")
        .or_else(|| t.strip_prefix("```"))
        .map(|r| r.trim_end().trim_end_matches("```"))
        .unwrap_or(t)
        .trim();
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        return match v {
            Value::Array(a) => Some(a),
            Value::Object(o) => o.into_iter().find_map(|(_, v)| v.as_array().cloned()),
            _ => None,
        };
    }
    let (start, end) = (t.find('[')?, t.rfind(']')?);
    (start < end)
        .then(|| serde_json::from_str::<Vec<Value>>(&t[start..=end]).ok())
        .flatten()
}

/// Whether an ISIN is structurally correct: two letters (the country), nine letters or digits,
/// and a check digit that matches (ISO 6166: letters become 10..35, then the Luhn sum).
pub fn isin_ok(isin: &str) -> bool {
    let b = isin.as_bytes();
    if b.len() != 12
        || !b[..2].iter().all(u8::is_ascii_uppercase)
        || !b[2..11]
            .iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        || !b[11].is_ascii_digit()
    {
        return false;
    }
    let digits: String = b[..11]
        .iter()
        .map(|&c| {
            if c.is_ascii_digit() {
                (c - b'0').to_string()
            } else {
                (u32::from(c - b'A') + 10).to_string()
            }
        })
        .collect();
    let sum: u32 = digits
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, d)| {
            let d = u32::from(d - b'0');
            if i % 2 == 0 {
                let x = d * 2;
                x / 10 + x % 10
            } else {
                d
            }
        })
        .sum();
    (10 - sum % 10) % 10 == u32::from(b[11] - b'0')
}

/// Whether a MIC is structurally correct: four letters or digits (ISO 10383).
pub fn mic_ok(mic: &str) -> bool {
    mic.len() == 4 && mic.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// The region of an instrument: by its exchange where the MIC is a well-known one, otherwise by
/// the country in its ISIN. `None` when neither says.
pub fn region_of(isin: &str, mic: &str) -> Option<&'static str> {
    const AMERICAS_MIC: &[&str] = &[
        "XNYS", "XNAS", "ARCX", "BATS", "XASE", "XTSE", "XTSX", "BVMF", "XMEX", "XBUE", "XSGO", "XBOG",
        "XLIM",
    ];
    const EMEA_MIC: &[&str] = &[
        "XLON", "XETR", "XFRA", "XPAR", "XAMS", "XBRU", "XLIS", "XMIL", "XMAD", "XSWX", "XVTX", "XSTO",
        "XCSE", "XHEL", "XOSL", "XWBO", "XWAR", "XPRA", "XBUD", "XATH", "XIST", "XJSE", "XTAE", "XSAU",
        "XDFM", "XADS", "XQAT", "XDUB", "XCAI",
    ];
    const APAC_MIC: &[&str] = &[
        "XTKS", "XOSE", "XHKG", "XSHG", "XSHE", "XKRX", "XKOS", "XTAI", "ROCO", "XSES", "XASX", "XNZE",
        "XBOM", "XNSE", "XIDX", "XKLS", "XBKK", "XPHS", "XHOS", "XSTC",
    ];
    if AMERICAS_MIC.contains(&mic) {
        return Some("Americas");
    }
    if EMEA_MIC.contains(&mic) {
        return Some("EMEA");
    }
    if APAC_MIC.contains(&mic) {
        return Some("APAC");
    }
    const AMERICAS: &[&str] = &[
        "US", "CA", "MX", "BR", "AR", "CL", "CO", "PE", "UY", "PA", "BM", "KY", "VG", "PR",
    ];
    const APAC: &[&str] = &[
        "JP", "HK", "CN", "KR", "TW", "SG", "AU", "NZ", "IN", "ID", "MY", "TH", "PH", "VN", "PK", "BD", "LK",
        "MO",
    ];
    let country = isin.get(..2)?;
    if AMERICAS.contains(&country) {
        Some("Americas")
    } else if APAC.contains(&country) {
        Some("APAC")
    } else if country.chars().all(|c| c.is_ascii_uppercase()) && country != "XS" && country != "EU" {
        Some("EMEA")
    } else {
        None
    }
}

/// Checks a model's answer as the competition would, and writes it out as it should be pasted.
pub fn check_output(text: &str) -> Checked {
    let mut problems = Vec::new();
    let mut warnings = Vec::new();
    let Some(items) = array_in(text) else {
        return Checked {
            positions: Vec::new(),
            json: String::new(),
            problems: vec!["the answer is not a JSON array of positions".into()],
            warnings,
            regions: BTreeMap::new(),
            sectors: BTreeMap::new(),
        };
    };
    if items.is_empty() {
        problems.push("the array is empty".into());
    }
    let mut positions = Vec::new();
    let mut sectors = BTreeMap::new();
    let mut seen = HashSet::new();
    for (n, item) in items.iter().enumerate() {
        let at = format!("position {}", n + 1);
        let text = |k: &str| {
            item.get(k)
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("")
                .to_string()
        };
        let company = text("company_name");
        let ticker = text("ticker");
        let isin = text("isin").to_ascii_uppercase();
        let mic = text("mic").to_ascii_uppercase();
        let confidence = item.get("confidence_score").and_then(Value::as_f64);
        let horizon = item.get("investment_horizon").and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
        });
        let ret = item.get("return_prediction").and_then(Value::as_f64);
        let name = if company.is_empty() {
            at.clone()
        } else {
            format!("{at} ({company})")
        };
        let mut fine = true;
        for (k, v) in [("company_name", &company), ("ticker", &ticker)] {
            if v.is_empty() {
                problems.push(format!("{name}: `{k}` is missing"));
                fine = false;
            }
        }
        if !isin_ok(&isin) {
            problems.push(format!(
                "{name}: ISIN `{isin}` is not structurally correct (12 characters, its check digit matching)"
            ));
            fine = false;
        } else if !seen.insert(isin.clone()) {
            problems.push(format!("{name}: ISIN {isin} appears twice"));
            fine = false;
        }
        if !mic_ok(&mic) {
            problems.push(format!("{name}: MIC `{mic}` is not four letters or digits"));
            fine = false;
        }
        match confidence {
            Some(c) if (-1.0..=1.0).contains(&c) => {}
            Some(c) => {
                problems.push(format!("{name}: confidence_score {c} is outside -1 to 1"));
                fine = false;
            }
            None => {
                problems.push(format!("{name}: confidence_score is not a number"));
                fine = false;
            }
        }
        match horizon {
            Some(h) if h >= 1 => {}
            _ => {
                problems.push(format!(
                    "{name}: investment_horizon must be a whole number of trading days"
                ));
                fine = false;
            }
        }
        match ret {
            Some(r) if r > 0.0 => {}
            Some(r) => {
                problems.push(format!(
                    "{name}: return_prediction {r} must be positive (the direction is the confidence's sign)"
                ));
                fine = false;
            }
            None => {
                problems.push(format!("{name}: return_prediction is not a number"));
                fine = false;
            }
        }
        if fine {
            if let Some(s) = ["gics_sector", "sector"]
                .iter()
                .find_map(|k| item.get(*k).and_then(Value::as_str))
                .and_then(sector_named)
            {
                sectors.insert(isin.clone(), s.to_string());
            }
            positions.push(Position {
                company_name: company,
                ticker,
                isin,
                mic,
                confidence_score: confidence.unwrap_or_default(),
                investment_horizon: horizon.unwrap_or_default(),
                return_prediction: ret.unwrap_or_default(),
            });
        }
    }
    if !positions.is_empty() {
        let horizons: HashSet<i64> = positions.iter().map(|p| p.investment_horizon).collect();
        if horizons.len() == 1 && positions.len() > 3 {
            warnings.push("every position has the same horizon: tie each to its own event (an earnings date, a known catalyst)".into());
        }
        if !(30..=70).contains(&positions.len()) {
            warnings.push(format!("{} positions; about 50 is recommended", positions.len()));
        }
        let zero = positions.iter().filter(|p| p.confidence_score == 0.0).count();
        if zero > 0 {
            warnings.push(format!("{zero} position(s) with confidence 0 take no position"));
        }
        let lean = side_balance(&positions);
        if lean > 0.3 {
            let long: f64 = positions.iter().map(|p| p.confidence_score.max(0.0)).sum();
            let short: f64 = positions.iter().map(|p| (-p.confidence_score).max(0.0)).sum();
            warnings.push(format!(
                "the list leans {}: {:.0}% of its conviction is on that side; a list with as much long as short conviction earns from picking stocks, not from the market moving",
                if long >= short { "long" } else { "short" },
                100.0 * long.max(short) / (long + short).max(1e-9)
            ));
        }
        let distinct: HashSet<i64> = positions
            .iter()
            .map(|p| (p.confidence_score * 100.0).round() as i64)
            .collect();
        if positions.len() >= 10 && distinct.len() * 4 < positions.len() {
            warnings.push(format!(
                "only {} different confidence values over {} positions: rank each side so conviction is graded",
                distinct.len(),
                positions.len()
            ));
        }
    }
    let mut regions = BTreeMap::new();
    for p in &positions {
        *regions
            .entry(region_of(&p.isin, &p.mic).unwrap_or("unknown").to_string())
            .or_insert(0) += 1;
    }
    let json = serde_json::to_string_pretty(&positions).unwrap_or_default();
    Checked {
        positions,
        json,
        problems,
        warnings,
        regions,
        sectors,
    }
}

impl Checked {
    /// The instruments to keep for this output, with their sectors.
    pub fn instruments(&self) -> Vec<SpcInstrument> {
        self.positions
            .iter()
            .map(|p| SpcInstrument {
                isin: p.isin.clone(),
                ticker: p.ticker.clone(),
                mic: p.mic.clone(),
                company: p.company_name.clone(),
                confidence: p.confidence_score,
                horizon: p.investment_horizon,
                ret: p.return_prediction,
                sector: self.sectors.get(&p.isin).cloned(),
                listing: None,
                listing_detail: None,
            })
            .collect()
    }
}

/// The update frequency that suits the horizons: the median horizon in trading days.
pub fn frequency_for(positions: &[Position]) -> &'static str {
    let mut h: Vec<i64> = positions.iter().map(|p| p.investment_horizon).collect();
    if h.is_empty() {
        return "Weekly";
    }
    h.sort_unstable();
    match h[h.len() / 2] {
        ..=5 => "Daily",
        6..=25 => "Weekly",
        26..=70 => "Monthly",
        _ => "Quarterly",
    }
}

/// The competition's model family for a provider and model id (`Claude` for `claude-…`).
pub fn model_family(provider: &str, model: &str) -> String {
    let both = format!("{provider} {model}").to_ascii_lowercase();
    let pairs = [
        ("claude", "Claude"),
        ("anthropic", "Claude"),
        ("gemini", "Gemini"),
        ("deepseek", "DeepSeek"),
        ("kimi", "Kimi"),
        ("moonshot", "Kimi"),
        ("qwen", "Qwen3"),
        ("glm", "GLM"),
        ("zhipu", "GLM"),
        ("llama", "Llama"),
        ("minimax", "Minimax"),
        ("mistral", "Mistral"),
        ("gpt", "GPT"),
        ("openai", "GPT"),
        ("o1", "GPT"),
        ("o3", "GPT"),
        ("o4", "GPT"),
    ];
    pairs
        .iter()
        .find(|(k, _)| both.contains(k))
        .map_or_else(|| "Claude".to_string(), |(_, v)| (*v).to_string())
}

/// What all your prompts cover, against the competition's rules.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Coverage {
    pub prompts: usize,
    /// With a non-zero weight.
    pub active: usize,
    pub tested: usize,
    pub submitted: usize,
    /// Different instruments across every passing output.
    pub instruments: usize,
    /// Segments at least one prompt counts for, with how many prompts.
    pub segments: Vec<(String, usize)>,
    /// The most prompts any one instrument is in, and which instrument.
    pub most_shared: Option<(String, usize)>,
    /// Instruments in more prompts than the competition allows.
    pub over_limit: Vec<(String, usize)>,
    /// Prompts kept in the last 24 hours.
    pub today: usize,
    /// What is still short of the rules, in words.
    pub short: Vec<String>,
}

/// The segments a prompt counts for, as the competition counts them: each region and each sector
/// holding 10% or more of its instruments. Regions come from each instrument's exchange or ISIN
/// country; sectors from each company's GICS sector, and only when no company's sector is known,
/// from the sector the prompt was written for.
pub fn segments_of(prompt: &SpcPrompt, instruments: &[&SpcInstrument]) -> Vec<String> {
    let mut out = Vec::new();
    if instruments.is_empty() {
        return out;
    }
    let floor = SEGMENT_SHARE * instruments.len() as f64;
    let mut by: HashMap<&str, usize> = HashMap::new();
    for i in instruments {
        if let Some(r) = region_of(&i.isin, &i.mic) {
            *by.entry(r).or_default() += 1;
        }
        if let Some(s) = i.sector.as_deref().and_then(sector_named) {
            *by.entry(s).or_default() += 1;
        }
    }
    for seg in REGIONS.iter().chain(SECTORS.iter()) {
        if by.get(seg).copied().unwrap_or(0) as f64 >= floor {
            out.push((*seg).to_string());
        }
    }
    if instruments.iter().all(|i| i.sector.is_none())
        && let Some(s) = prompt.sector.as_deref().and_then(sector_named)
    {
        out.push(s.to_string());
    }
    out
}

pub fn coverage(store: &Store) -> pw_store::Result<Coverage> {
    let prompts = store.spc_prompts()?;
    let all = store.spc_instruments()?;
    let mut by_prompt: HashMap<&str, Vec<&SpcInstrument>> = HashMap::new();
    let mut by_isin: HashMap<&str, usize> = HashMap::new();
    for (p, i) in &all {
        by_prompt.entry(p.as_str()).or_default().push(i);
        *by_isin.entry(i.isin.as_str()).or_default() += 1;
    }
    let mut segments: BTreeMap<String, usize> = BTreeMap::new();
    for p in &prompts {
        let mine = by_prompt.get(p.id.as_str()).cloned().unwrap_or_default();
        for s in segments_of(p, &mine) {
            *segments.entry(s).or_default() += 1;
        }
    }
    let most_shared = by_isin
        .iter()
        .max_by_key(|(isin, n)| (**n, std::cmp::Reverse(**isin)))
        .map(|(i, n)| ((*i).to_string(), *n));
    let mut over_limit: Vec<(String, usize)> = by_isin
        .iter()
        .filter(|(_, n)| **n > MAX_PROMPTS_PER_INSTRUMENT)
        .map(|(i, n)| ((*i).to_string(), *n))
        .collect();
    over_limit.sort();
    let today = store.spc_prompts_since(pw_store::now_ms() - 86_400_000)? as usize;
    let mut c = Coverage {
        prompts: prompts.len(),
        active: prompts.iter().filter(|p| p.weight > 0.0).count(),
        tested: prompts.iter().filter(|p| p.status == "tested").count(),
        submitted: prompts.iter().filter(|p| p.status == "submitted").count(),
        instruments: by_isin.len(),
        segments: segments.into_iter().collect(),
        most_shared,
        over_limit,
        today,
        short: Vec::new(),
    };
    if c.instruments < TARGET_INSTRUMENTS {
        c.short.push(format!(
            "{} of {TARGET_INSTRUMENTS} different instruments",
            c.instruments
        ));
    }
    if c.segments.len() < TARGET_SEGMENTS {
        c.short.push(format!(
            "{} of the {TARGET_SEGMENTS} segments needed (of 14)",
            c.segments.len()
        ));
    }
    if !c.over_limit.is_empty() {
        c.short.push(format!(
            "{} instrument(s) in more than {MAX_PROMPTS_PER_INSTRUMENT} prompts",
            c.over_limit.len()
        ));
    }
    if c.active > MAX_ACTIVE {
        c.short
            .push(format!("{} active prompts; at most {MAX_ACTIVE}", c.active));
    }
    Ok(c)
}

/// The share of a prompt's instruments other prompts already hold.
pub fn overlap(store: &Store, prompt_id: &str, instruments: &[SpcInstrument]) -> pw_store::Result<f64> {
    if instruments.is_empty() {
        return Ok(0.0);
    }
    let others: HashSet<String> = store
        .spc_instruments()?
        .into_iter()
        .filter(|(p, _)| p != prompt_id)
        .map(|(_, i)| i.isin)
        .collect();
    let shared = instruments.iter().filter(|i| others.contains(&i.isin)).count();
    Ok(shared as f64 / instruments.len() as f64)
}

/// The weight to give a prompt: none when its output fails, less the more of its names other
/// prompts already hold (the competition wants little intersection), more when it is a full,
/// varied portfolio.
pub fn suggested_weight(checked: &Checked, overlap: f64) -> f64 {
    if !checked.problems.is_empty() || checked.positions.is_empty() {
        return 0.0;
    }
    let mut w = 0.6 - 0.4 * overlap.clamp(0.0, 1.0);
    if checked.warnings.is_empty() {
        w += 0.1;
    }
    if checked.positions.len() < 20 {
        w -= 0.2;
    }
    (w.clamp(0.05, 1.0) * 100.0).round() / 100.0
}

/// How the prompt texts already written read, briefly, for the Engineer to steer clear of.
pub fn written_so_far(store: &Store) -> pw_store::Result<Value> {
    let prompts = store.spc_prompts()?;
    let all = store.spc_instruments()?;
    let mut counts: HashMap<String, (usize, String)> = HashMap::new();
    for (_, i) in &all {
        let e = counts.entry(i.isin.clone()).or_insert((0, i.ticker.clone()));
        e.0 += 1;
    }
    let mut crowded: Vec<(String, usize)> = counts.into_values().map(|(n, t)| (t, n)).collect();
    crowded.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let c = coverage(store)?;
    let covered: Vec<&str> = c.segments.iter().map(|(s, _)| s.as_str()).collect();
    let open: Vec<&str> = REGIONS
        .iter()
        .chain(SECTORS.iter())
        .copied()
        .filter(|s| !covered.contains(s))
        .collect();
    Ok(json!({
        "existing": prompts.iter().take(60).map(|p| json!({
            "name": p.name, "thesis": p.thesis, "region": p.region, "sector": p.sector,
        })).collect::<Vec<_>>(),
        "mostUsedTickers": crowded.into_iter().take(80).map(|(t, _)| t).collect::<Vec<_>>(),
        "segmentsNotYetCovered": open,
        "instrumentsCovered": c.instruments,
    }))
}

/// Word-trigram overlap of two texts (0 to 1): how much one prompt reads like another.
pub fn similarity(a: &str, b: &str) -> f64 {
    let grams = |t: &str| -> HashSet<String> {
        let w: Vec<String> = t
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect();
        w.windows(3).map(|g| g.join(" ")).collect()
    };
    let (x, y) = (grams(a), grams(b));
    if x.is_empty() || y.is_empty() {
        return 0.0;
    }
    x.intersection(&y).count() as f64 / x.union(&y).count() as f64
}

/// The kept prompt a new text reads most like, when it reads too much like it to be new.
pub fn repeats(store: &Store, text: &str, except: Option<&str>) -> pw_store::Result<Option<(String, f64)>> {
    let mut best: Option<(String, f64)> = None;
    for p in store.spc_prompts()? {
        if Some(p.id.as_str()) == except {
            continue;
        }
        let s = similarity(text, &p.prompt_text);
        if s >= 0.6 && best.as_ref().is_none_or(|(_, b)| s > *b) {
            best = Some((p.name.clone(), s));
        }
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lopsided_lists_and_unstable_runs_are_warned_about() {
        let pos = |isin: &str, c: f64| Position {
            company_name: "Co".into(),
            ticker: "T".into(),
            isin: isin.into(),
            mic: "XNAS".into(),
            confidence_score: c,
            investment_horizon: 20,
            return_prediction: 0.03,
        };
        assert_eq!(side_balance(&[pos("A", 0.5), pos("B", -0.5)]), 0.0);
        assert!((side_balance(&[pos("A", 0.9), pos("B", 0.6), pos("C", -0.5)]) - 0.5).abs() < 1e-9);
        let line = |isin: &str, c: f64| {
            format!(
                r#"{{"company_name":"Co","ticker":"T","isin":"{isin}","mic":"XNAS","confidence_score":{c},"investment_horizon":20,"return_prediction":0.03}}"#
            )
        };
        let before = format!("[{},{}]", line("US0378331005", 0.8), line("US5949181045", -0.6));
        let same = check_output(&before);
        assert_eq!(stability(&before, &same), Some(1.0));
        let flipped = check_output(&format!(
            "[{},{}]",
            line("US0378331005", -0.8),
            line("US5949181045", -0.6)
        ));
        assert_eq!(stability(&before, &flipped), Some(0.5));
        assert!(stability_warning(0.4).unwrap().contains("Unstable"));
        assert!(stability_warning(0.8).is_none());
        let all_long = check_output(&format!(
            "[{},{}]",
            line("US0378331005", 0.8),
            line("US5949181045", 0.6)
        ));
        assert!(
            all_long.warnings.iter().any(|w| w.contains("leans long")),
            "{:?}",
            all_long.warnings
        );
    }

    #[test]
    fn isins_and_mics_are_checked_by_structure() {
        for good in [
            "US0378331005",
            "US5949181045",
            "US67066G1040",
            "US88160R1014",
            "US4581401001",
            "GB0002634946",
            "DE0007164600",
            "JP3633400001",
        ] {
            assert!(isin_ok(good), "{good}");
        }
        for bad in [
            "US0378331006",
            "US037833100",
            "us0378331005",
            "U10378331005",
            "US037833100X",
        ] {
            assert!(!isin_ok(bad), "{bad}");
        }
        assert!(mic_ok("XNAS") && mic_ok("XETR") && !mic_ok("NASDAQ") && !mic_ok("xnas"));
        assert_eq!(region_of("US0378331005", "XNAS"), Some("Americas"));
        assert_eq!(region_of("DE0007164600", "XETR"), Some("EMEA"));
        assert_eq!(region_of("JP3633400001", "XTKS"), Some("APAC"));
        assert_eq!(
            region_of("GB0002634946", "ZZZZ"),
            Some("EMEA"),
            "by the ISIN's country"
        );
    }

    #[test]
    fn outputs_are_checked_as_the_competition_validates_them() {
        let ok = r#"Here you go:
```json
[
  {"company_name":"Apple Inc.","ticker":"AAPL","isin":"US0378331005","mic":"XNAS","confidence_score":0.82,"investment_horizon":22,"return_prediction":0.045},
  {"company_name":"Microsoft Corporation","ticker":"MSFT","isin":"US5949181045","mic":"XNAS","confidence_score":0.76,"investment_horizon":30,"return_prediction":0.038},
  {"company_name":"Tesla Inc.","ticker":"TSLA","isin":"US88160R1014","mic":"XNAS","confidence_score":-0.58,"investment_horizon":15,"return_prediction":0.032}
]
```"#;
        let c = check_output(ok);
        assert!(c.problems.is_empty(), "{:?}", c.problems);
        assert_eq!(c.positions.len(), 3);
        assert!(c.json.starts_with('['));
        assert_eq!(c.regions.get("Americas"), Some(&3));
        assert_eq!(frequency_for(&c.positions), "Weekly");
        assert!(c.warnings.iter().any(|w| w.contains("about 50")));
        // Under a key, too.
        assert_eq!(
            check_output(&format!("{{\"positions\": {}}}", c.json))
                .positions
                .len(),
            3
        );
        // A sector the run gave is read (in any case), and kept out of what is pasted.
        let with = r#"[{"company_name":"Apple Inc.","ticker":"AAPL","isin":"US0378331005","mic":"XNAS","confidence_score":0.5,"investment_horizon":20,"return_prediction":0.03,"gics_sector":"information technology"}]"#;
        let s = check_output(with);
        assert_eq!(
            s.sectors.get("US0378331005").map(String::as_str),
            Some("Information Technology")
        );
        assert!(!s.json.contains("gics_sector"));
        assert_eq!(
            s.instruments()[0].sector.as_deref(),
            Some("Information Technology")
        );
        let bad = r#"[{"company_name":"X","ticker":"X","isin":"US0378331006","mic":"NASDAQ","confidence_score":1.5,"investment_horizon":2.5,"return_prediction":-0.1}]"#;
        let c = check_output(bad);
        assert_eq!(c.problems.len(), 5, "{:?}", c.problems);
        assert!(check_output("no json here").problems[0].contains("not a JSON array"));
        assert_eq!(suggested_weight(&c, 0.0), 0.0);
    }

    #[test]
    fn model_families_follow_the_competitions_list() {
        assert_eq!(model_family("anthropic", "claude-opus-x"), "Claude");
        assert_eq!(model_family("openrouter", "deepseek/deepseek-chat"), "DeepSeek");
        assert_eq!(model_family("openai", "gpt-5"), "GPT");
        assert_eq!(model_family("ollama", "qwen3:8b"), "Qwen3");
        assert!(
            similarity(
                "buy firms with rising free cash flow",
                "Buy firms with rising free cash flow!"
            ) > 0.99
        );
        assert!(
            similarity(
                "long quality compounders in Japan",
                "short levered retailers in Europe"
            ) < 0.1
        );
    }
}
