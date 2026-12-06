//! What a data field measures, read from its id and BRAIN's description, so operators are chosen to
//! suit it: a vector of event timestamps is counted (`vec_count`), a vector of amounts summed, of
//! scores averaged; a date is turned into days since it changed, never ranked as a number; only a
//! price or a size goes into `log`, and a ratio divides like with like.

use serde::Serialize;

/// What a field's values are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Meaning {
    /// A date or time (of an event, an announcement).
    Timestamp,
    /// Yes or no, 1 or 0.
    Flag,
    /// A number of things (events, analysts, articles).
    Count,
    /// A change, a return, a growth rate, a surprise or a revision: signed.
    Change,
    /// A price.
    Price,
    /// An amount that is positive by nature: volume, market cap, assets, sales.
    Size,
    /// A ratio, a margin or a yield.
    Ratio,
    /// A score, a rating, a rank, a sentiment or a probability.
    Score,
    /// Anything else.
    Level,
}

impl Meaning {
    pub fn label(self) -> &'static str {
        match self {
            Meaning::Timestamp => "date or time",
            Meaning::Flag => "yes/no flag",
            Meaning::Count => "count",
            Meaning::Change => "change or return",
            Meaning::Price => "price",
            Meaning::Size => "size or amount",
            Meaning::Ratio => "ratio",
            Meaning::Score => "score",
            Meaning::Level => "level",
        }
    }

    /// Whether the values are positive by nature (they may go into `log` or `sqrt`).
    pub fn positive(self) -> bool {
        matches!(self, Meaning::Price | Meaning::Size)
    }

    /// The vector reducer that suits a VECTOR field of this meaning: events are counted, amounts
    /// and counts summed, everything else averaged.
    pub fn reducer(self) -> &'static str {
        match self {
            Meaning::Timestamp | Meaning::Flag => "vec_count",
            Meaning::Count | Meaning::Size => "vec_sum",
            _ => "vec_avg",
        }
    }
}

fn any(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| text.contains(w))
}

/// What a field measures, from its id and description (either may be empty).
pub fn meaning(id: &str, description: Option<&str>) -> Meaning {
    let id = id.to_ascii_lowercase();
    let d = description.unwrap_or_default().to_ascii_lowercase();
    let both = format!("{id} {d}");
    let id_ends = |s: &[&str]| s.iter().any(|x| id.ends_with(x));
    if id_ends(&["_date", "_time", "_ts", "_dt", "_timestamp"])
        || any(
            &d,
            &[
                "timestamp",
                "date of",
                "time of",
                "datetime",
                "announcement date",
                "report date",
                "epoch",
            ],
        )
    {
        return Meaning::Timestamp;
    }
    if any(
        &d,
        &[
            "flag",
            "indicator",
            "whether",
            "boolean",
            "dummy",
            "1 if",
            "binary",
        ],
    ) || id_ends(&["_flag", "_ind"])
    {
        return Meaning::Flag;
    }
    if any(&d, &["number of", "count of", "how many"]) || any(&id, &["_cnt", "count", "num_", "_num"]) {
        return Meaning::Count;
    }
    if any(
        &both,
        &[
            "return",
            "change",
            "growth",
            "surprise",
            "revision",
            "chg",
            "delta",
            "momentum",
            "pct_",
            "percent change",
        ],
    ) {
        return Meaning::Change;
    }
    if any(
        &both,
        &[
            "ratio",
            "margin",
            "yield",
            "multiple",
            " per ",
            "to equity",
            "to assets",
            "_to_",
        ],
    ) {
        return Meaning::Ratio;
    }
    if any(
        &both,
        &[
            "score",
            "rating",
            "rank",
            "sentiment",
            "probability",
            "percentile",
            "quality",
        ],
    ) {
        return Meaning::Score;
    }
    if any(&id, &["close", "open", "high", "low", "vwap", "price"]) || any(&d, &["price"]) {
        return Meaning::Price;
    }
    if any(
        &both,
        &[
            "volume",
            "adv",
            "cap",
            "assets",
            "sales",
            "revenue",
            "shares",
            "liabilities",
            "equity",
            "debt",
            "cash",
            "employees",
            "inventory",
            "enterprise value",
            "amount",
        ],
    ) {
        return Meaning::Size;
    }
    Meaning::Level
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_are_read_by_what_they_measure() {
        assert_eq!(meaning("nws12_event_date", None), Meaning::Timestamp);
        assert_eq!(
            meaning("x1", Some("Timestamp of the news item")),
            Meaning::Timestamp
        );
        assert_eq!(
            meaning("x2", Some("Number of analysts covering the stock")),
            Meaning::Count
        );
        assert_eq!(meaning("est_eps_revision", None), Meaning::Change);
        assert_eq!(meaning("returns", None), Meaning::Change);
        assert_eq!(meaning("close", None), Meaning::Price);
        assert_eq!(meaning("assets", None), Meaning::Size);
        assert_eq!(meaning("debt_to_equity", None), Meaning::Ratio);
        assert_eq!(
            meaning("snt_buzz", Some("Sentiment score of the day's news")),
            Meaning::Score
        );
        assert_eq!(
            meaning("x3", Some("1 if the company paid a dividend")),
            Meaning::Flag
        );
        assert_eq!(meaning("x4", None), Meaning::Level);
        assert_eq!(Meaning::Timestamp.reducer(), "vec_count");
        assert_eq!(Meaning::Size.reducer(), "vec_sum");
        assert_eq!(Meaning::Score.reducer(), "vec_avg");
        assert!(Meaning::Price.positive() && !Meaning::Change.positive() && !Meaning::Count.positive());
    }
}
