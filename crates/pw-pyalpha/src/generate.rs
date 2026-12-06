//! Python alphas drafted from the matrix fields you choose, without AI: each one composed
//! ([`crate::compose`]) from NumPy steps into an operation of its own, written as a helper
//! function, in BRAIN's form (the fields listed in the decorator, the universe masked, a float32
//! return) and checked like any Python alpha before it is offered. There is no fixed list of
//! shapes.

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PyDraft {
    /// The function's name, also the draft's.
    pub name: String,
    /// What it does, in a sentence.
    pub idea: String,
    pub code: String,
    pub fields: Vec<String>,
    /// Days of history it reads (the lookback to set).
    pub lookback: u32,
}

pub(crate) fn write(
    name: &str,
    idea: &str,
    fields: &[&str],
    helpers: &[(&str, &str)],
    need: u32,
    body: &str,
) -> String {
    let mut out =
        String::from("from brain.alphas import alpha\nimport numpy as np\nimport numpy.typing as npt\n\n\n");
    out.push_str(&format!("LOOKBACK_DAYS = {need}\n\n\n"));
    for (_, text) in helpers {
        out.push_str(text);
        out.push_str("\n\n");
    }
    let listed = fields
        .iter()
        .map(|f| format!("{f:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let first = fields[0];
    out.push_str(&format!(
        "@alpha(data=[{listed}], store=[])\ndef {name}(data, store) -> npt.NDArray[np.float32]:\n    # {idea}\n    if data.{first}.shape[0] < LOOKBACK_DAYS:\n        return np.full(data.{first}.shape[1], np.nan, dtype=np.float32)\n\n{body}\n    alpha_values[~data.universe[-1].astype(bool)] = np.nan\n\n    return alpha_values.astype(np.float32)\n"
    ));
    out
}

/// Up to `count` drafts from `fields` (matrix fields only), varied by `seed`, each a different
/// composition.
pub fn generate(fields: &[String], count: usize, seed: u64) -> Vec<PyDraft> {
    let fields: Vec<&str> = fields
        .iter()
        .map(String::as_str)
        .filter(|f| !f.trim().is_empty())
        .collect();
    if fields.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<PyDraft> = Vec::new();
    let mut k = seed;
    let mut tries = 0;
    while out.len() < count && tries < count * 20 {
        tries += 1;
        k = k
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        if let Some(draft) = crate::compose::compose(&fields, k)
            && !out.iter().any(|d| d.name == draft.name)
        {
            out.push(draft);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drafts_are_compositions_in_brains_form() {
        let fields = vec!["close".to_string(), "volume".to_string()];
        let drafts = generate(&fields, 10, 3);
        assert_eq!(drafts.len(), 10);
        for d in &drafts {
            let r = crate::check(&d.code, &pw_fx::NoCatalog);
            assert!(
                r.diagnostics.is_empty(),
                "{}: {:#?}\n{}",
                d.name,
                r.diagnostics,
                d.code
            );
            assert!(
                d.code.contains("_signal("),
                "each has a helper of its own: {}",
                d.name
            );
        }
        assert!(
            generate(&["close".to_string()], 6, 1)
                .iter()
                .all(|d| d.fields == ["close"]),
            "one field: only that field"
        );
        assert!(generate(&[], 6, 1).is_empty());
        assert_ne!(
            generate(&fields, 3, 1),
            generate(&fields, 3, 2),
            "the seed varies them"
        );
    }
}
