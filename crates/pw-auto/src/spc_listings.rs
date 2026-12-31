//! Whether an SPC output's instruments are real listings: each ISIN looked up on OpenFIGI (the
//! open identifier service), first on the exchange the output names (its MIC), then anywhere. Only
//! the ISINs and MICs are sent. Without an API key OpenFIGI takes 10 lookups a request and 25
//! requests a minute, which is enough for a portfolio of 50 in under half a minute; with a key
//! (free at openfigi.com) 100 a request. An answer that cannot be read leaves an instrument
//! unchecked, never wrong.

use std::collections::HashMap;
use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};

pub const OPENFIGI: &str = "https://api.openfigi.com/";

/// What the lookup found for one instrument.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ListingStatus {
    /// Listed on the exchange the output names.
    Listed,
    /// A real ISIN, but not listed on that exchange.
    OtherExchange,
    /// ISIN and venue resolve, but the listing reports a different ticker.
    TickerMismatch,
    /// No such ISIN.
    NotFound,
    /// The lookup failed or its answer could not be read.
    Unchecked,
}

impl ListingStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ListingStatus::Listed => "listed",
            ListingStatus::OtherExchange => "otherExchange",
            ListingStatus::TickerMismatch => "tickerMismatch",
            ListingStatus::NotFound => "notFound",
            ListingStatus::Unchecked => "unchecked",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub isin: String,
    pub status: ListingStatus,
    /// What OpenFIGI calls it, where it trades, or why it could not be checked.
    pub detail: String,
}

/// One instrument to look up.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Lookup {
    pub isin: String,
    pub mic: String,
    pub ticker: String,
}

/// Looks every instrument up. `base` is OpenFIGI's address ([`OPENFIGI`]); `key` an optional
/// OpenFIGI API key.
pub async fn verify(base: &str, key: Option<&str>, items: &[Lookup]) -> Result<Vec<Listing>, String> {
    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(60))
        .user_agent(concat!("pitwall/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())?;
    let url = format!("{}/v3/mapping", base.trim_end_matches('/'));
    let key = key.map(str::trim).filter(|k| !k.is_empty());
    let (per_request, pause) = if key.is_some() {
        (100, Duration::from_millis(300))
    } else {
        (10, Duration::from_millis(2_500))
    };
    let mut out: HashMap<&Lookup, Listing> = HashMap::new();
    let mut first = true;
    // On the named exchange first.
    let mut misses: Vec<&Lookup> = Vec::new();
    for chunk in items.chunks(per_request) {
        if !first {
            tokio::time::sleep(pause).await;
        }
        first = false;
        let jobs: Vec<Value> = chunk
            .iter()
            .map(|l| json!({"idType": "ID_ISIN", "idValue": l.isin, "micCode": l.mic}))
            .collect();
        match ask(&http, &url, key, &jobs).await {
            Ok(answers) => {
                for (l, a) in chunk.iter().zip(answers.iter()) {
                    match found(a) {
                        Found::Data(d) => {
                            let names = describe(d);
                            let ticker_ok = d.iter().any(|x| same_ticker(x, &l.ticker));
                            out.insert(
                                l,
                                Listing {
                                    isin: l.isin.clone(),
                                    status: if ticker_ok { ListingStatus::Listed } else { ListingStatus::TickerMismatch },
                                    detail: if ticker_ok {
                                        names
                                    } else {
                                        format!("{names} (ticker there: not {})", l.ticker)
                                    },
                                },
                            );
                        }
                        Found::None => misses.push(l),
                        Found::Error(e) => {
                            out.insert(l, unchecked(&l.isin, &e));
                        }
                    }
                }
            }
            Err(e) => {
                for l in chunk {
                    out.insert(l, unchecked(&l.isin, &e));
                }
            }
        }
    }
    // Then anywhere, for the ones the named exchange does not have.
    for chunk in misses.chunks(per_request) {
        tokio::time::sleep(pause).await;
        let jobs: Vec<Value> = chunk
            .iter()
            .map(|l| json!({"idType": "ID_ISIN", "idValue": l.isin}))
            .collect();
        match ask(&http, &url, key, &jobs).await {
            Ok(answers) => {
                for (l, a) in chunk.iter().zip(answers.iter()) {
                    let listing = match found(a) {
                        Found::Data(d) => Listing {
                            isin: l.isin.clone(),
                            status: ListingStatus::OtherExchange,
                            detail: format!("not on {}: {}", l.mic, describe(d)),
                        },
                        Found::None => Listing {
                            isin: l.isin.clone(),
                            status: ListingStatus::NotFound,
                            detail: "OpenFIGI has no such ISIN".into(),
                        },
                        Found::Error(e) => unchecked(&l.isin, &e),
                    };
                    out.insert(*l, listing);
                }
            }
            Err(e) => {
                for l in chunk {
                    out.insert(*l, unchecked(&l.isin, &e));
                }
            }
        }
    }
    Ok(items
        .iter()
        .map(|l| {
            out.get(l).cloned()
                .unwrap_or_else(|| unchecked(&l.isin, "no answer"))
        })
        .collect())
}

fn unchecked(isin: &str, why: &str) -> Listing {
    Listing {
        isin: isin.to_string(),
        status: ListingStatus::Unchecked,
        detail: format!("could not check: {why}"),
    }
}

enum Found<'a> {
    Data(&'a [Value]),
    None,
    Error(String),
}

fn found(answer: &Value) -> Found<'_> {
    if let Some(d) = answer
        .get("data")
        .and_then(Value::as_array)
        .filter(|d| !d.is_empty())
    {
        return Found::Data(d);
    }
    if answer.get("warning").is_some() || answer.get("data").is_some() {
        return Found::None;
    }
    match answer.get("error").and_then(Value::as_str) {
        Some(e) => Found::Error(e.to_string()),
        None => Found::Error("an answer OpenFIGI did not explain".into()),
    }
}

/// "APPLE INC · AAPL (US)", the first listing, for the record.
fn describe(data: &[Value]) -> String {
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let first = &data[0];
    let exchanges: Vec<String> = data
        .iter()
        .map(|d| s(d, "exchCode"))
        .filter(|e| !e.is_empty())
        .take(4)
        .collect();
    format!(
        "{} · {} ({})",
        s(first, "name"),
        s(first, "ticker"),
        exchanges.join(", ")
    )
}

/// Tickers alike apart from letter case and the separators exchanges use (`BRK/B`, `BRK.B`).
fn same_ticker(listing: &Value, ticker: &str) -> bool {
    let norm = |t: &str| {
        t.trim().chars()
            .map(|ch| if matches!(ch, '/' | '.' | '-' | ' ') { '.' } else { ch })
            .collect::<String>()
            .to_ascii_uppercase()
    };
    listing
        .get("ticker")
        .and_then(Value::as_str)
        .is_some_and(|t| !ticker.is_empty() && norm(t) == norm(ticker))
}

/// One request, waiting and asking again (up to three times) when OpenFIGI says to slow down.
async fn ask(
    http: &reqwest::Client,
    url: &str,
    key: Option<&str>,
    jobs: &[Value],
) -> Result<Vec<Value>, String> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        let mut req = http.post(url).json(jobs);
        if let Some(k) = key {
            req = req.header("X-OPENFIGI-APIKEY", k);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("OpenFIGI could not be reached ({e})"))?;
        let status = resp.status().as_u16();
        if status == 429 && attempt <= 3 {
            let wait = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok())
                .unwrap_or(15)
                .min(60);
            tokio::time::sleep(Duration::from_secs(wait)).await;
            continue;
        }
        if !(200..300).contains(&status) {
            let text = resp.text().await.unwrap_or_default();
            return Err(format!(
                "OpenFIGI said HTTP {status}: {}",
                text.chars().take(200).collect::<String>()
            ));
        }
        let v: Value = resp
            .json()
            .await
            .map_err(|e| format!("OpenFIGI's answer could not be read ({e})"))?;
        return match v {
            Value::Array(a) if a.len() == jobs.len() => Ok(a),
            _ => Err("OpenFIGI's answer did not match the lookups".into()),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tickers_match_apart_from_separators() {
        assert!(same_ticker(&json!({"ticker": "BRK/B"}), "brk.b"));
        assert!(!same_ticker(&json!({"ticker": "AAPL"}), "MSFT"));
        assert!(!same_ticker(&json!({"ticker": "BRK/B"}), "BRKB"));
        assert!(!same_ticker(&json!({}), "AAPL"));
    }
}
