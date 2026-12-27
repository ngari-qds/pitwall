//! The research agents' reach online: search papers (arXiv and Semantic Scholar, through their
//! public APIs), read a page as text, and render a page that needs a browser with a headless
//! Chromium (Chrome, Chromium, Edge or Brave already on this computer, run with `--dump-dom`).
//!
//! Guards: only `http` and `https`; never this computer or a private network (no `localhost`,
//! `10.*`, `192.168.*`, …); never BRAIN's own website (Pitwall reaches BRAIN only through its API);
//! pages capped in size and time. A PDF is read with `pdftotext` when it is installed.

use std::net::IpAddr;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use serde::Serialize;
use url::Url;

/// Hosts never fetched (BRAIN's site: Pitwall talks to BRAIN only through its API).
const BLOCKED: &[&str] = &["worldquantbrain.com", "worldquant.com"];
/// The most of a page kept as text.
const MAX_TEXT: usize = 24_000;
/// The most bytes read from a response.
const MAX_BYTES: usize = 3_000_000;

/// A page read as text.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub url: String,
    pub title: String,
    pub text: String,
    /// Links on the page (absolute, at most 30).
    pub links: Vec<String>,
    /// `fetch`, `browser` or `pdf`.
    pub via: &'static str,
}

/// A paper found by a search.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Paper {
    pub title: String,
    pub authors: Vec<String>,
    pub year: Option<i64>,
    pub url: String,
    pub summary: String,
    /// `arxiv` or `semanticscholar`.
    pub source: &'static str,
}

/// Web access for the agents.
#[derive(Debug, Clone)]
pub struct Web {
    http: reqwest::Client,
    /// The headless browser, when one is installed.
    pub browser: Option<PathBuf>,
    /// Tests may reach a local stand-in; nothing else may.
    allow_local: bool,
    arxiv: String,
    semantic_scholar: String,
}

impl Default for Web {
    fn default() -> Self {
        Self::new()
    }
}

impl Web {
    pub fn new() -> Self {
        let http = pw_ai::http_client()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .user_agent(concat!(
                "Pitwall/",
                env!("CARGO_PKG_VERSION"),
                " (research assistant; https://github.com/ngari-qds/next-gen)"
            ))
            // Every hop is checked as the first was: a redirect cannot lead to BRAIN's site, this
            // computer or a private network.
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                let host = attempt.url().host_str().unwrap_or_default().to_ascii_lowercase();
                if attempt.previous().len() >= 5 {
                    attempt.error("more than five redirects")
                } else if !matches!(attempt.url().scheme(), "http" | "https") || brain(&host) || local(&host)
                    || !attempt.url().username().is_empty() || attempt.url().password().is_some()
                {
                    let to = attempt.url().to_string();
                    attempt.error(format!("a redirect to {to} is not followed"))
                } else {
                    attempt.follow()
                }
            }))
            // A public name that resolves to this computer or a private network is refused too.
            .dns_resolver(std::sync::Arc::new(PublicOnly))
            .build()
            .unwrap_or_default();
        Self {
            http,
            browser: find_browser(),
            allow_local: false,
            arxiv: "https://export.arxiv.org/api/query".into(),
            semantic_scholar: "https://api.semanticscholar.org/graph/v1/paper/search".into(),
        }
    }

    /// For tests: a local stand-in serves both paper APIs and pages, and no browser is used.
    pub fn for_tests(base: &str) -> Self {
        Self {
            http: pw_ai::http_client()
                .no_proxy()
                .timeout(Duration::from_secs(10))
                .build()
                .unwrap_or_default(),
            allow_local: true,
            browser: None,
            arxiv: format!("{base}/arxiv"),
            semantic_scholar: format!("{base}/s2"),
        }
    }

    /// Uses this browser for [`Web::browse`] (`None`: pages are only fetched).
    pub fn with_browser(mut self, browser: Option<PathBuf>) -> Self {
        self.browser = browser;
        self
    }

    /// Whether a URL may be read: `http(s)`, not this computer or a private network, not BRAIN.
    pub fn allowed(&self, url: &str) -> Result<Url, String> {
        let u = Url::parse(url.trim()).map_err(|e| format!("not a web address ({e})"))?;
        if !matches!(u.scheme(), "http" | "https") {
            return Err("only http and https pages are read".into());
        }
        if !u.username().is_empty() || u.password().is_some() {
            return Err("URLs containing credentials are not read".into());
        }
        let host = u.host_str().unwrap_or_default().to_ascii_lowercase();
        if brain(&host) {
            return Err("BRAIN's own site is never read: Pitwall reaches BRAIN only through its API".into());
        }
        if !self.allow_local && local(&host) {
            return Err("pages on this computer or a private network are never read".into());
        }
        Ok(u)
    }

    /// Searches papers on arXiv and Semantic Scholar (each at most `limit`).
    pub async fn search_papers(&self, query: &str, limit: usize) -> Result<Vec<Paper>, String> {
        let limit = limit.clamp(1, 10);
        let (arxiv, s2) = tokio::join!(self.arxiv(query, limit), self.semantic_scholar(query, limit));
        let mut out = Vec::new();
        let mut errors = Vec::new();
        match arxiv {
            Ok(p) => out.extend(p),
            Err(e) => errors.push(format!("arXiv: {e}")),
        }
        match s2 {
            Ok(p) => out.extend(p),
            Err(e) => errors.push(format!("Semantic Scholar: {e}")),
        }
        if out.is_empty() && !errors.is_empty() {
            return Err(errors.join("; "));
        }
        // The same paper from both: once.
        let mut seen = std::collections::HashSet::new();
        out.retain(|p| seen.insert(p.title.to_ascii_lowercase()));
        Ok(out)
    }

    async fn arxiv(&self, query: &str, limit: usize) -> Result<Vec<Paper>, String> {
        let resp = self
            .http
            .get(&self.arxiv)
            .query(&[
                ("search_query", format!("all:{query}")),
                ("max_results", limit.to_string()),
                ("sortBy", "relevance".to_string()),
            ])
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }
        let xml = resp.text().await.map_err(|e| e.to_string())?;
        Ok(parse_arxiv(&xml))
    }

    async fn semantic_scholar(&self, query: &str, limit: usize) -> Result<Vec<Paper>, String> {
        let resp = self
            .http
            .get(&self.semantic_scholar)
            .query(&[
                ("query", query.to_string()),
                ("limit", limit.to_string()),
                ("fields", "title,abstract,url,year,authors".to_string()),
            ])
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }
        let v: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
        Ok(v.get("data")
            .and_then(serde_json::Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|p| {
                        Some(Paper {
                            title: p.get("title")?.as_str()?.trim().to_string(),
                            authors: p
                                .get("authors")
                                .and_then(serde_json::Value::as_array)
                                .map(|xs| {
                                    xs.iter()
                                        .filter_map(|x| x.get("name").and_then(serde_json::Value::as_str))
                                        .map(str::to_string)
                                        .take(6)
                                        .collect()
                                })
                                .unwrap_or_default(),
                            year: p.get("year").and_then(serde_json::Value::as_i64),
                            url: p.get("url").and_then(serde_json::Value::as_str)?.to_string(),
                            summary: clip(
                                p.get("abstract")
                                    .and_then(serde_json::Value::as_str)
                                    .unwrap_or(""),
                                1_500,
                            ),
                            source: "semanticscholar",
                        })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Reads a page as text (a PDF through `pdftotext` when it is installed).
    pub async fn fetch(&self, url: &str) -> Result<Page, String> {
        let u = self.allowed(url)?;
        let resp = self.http.get(u.clone()).send().await.map_err(|e| e.to_string())?;
        let status = resp.status();
        if !status.is_success() {
            return Err(format!("HTTP {status}"));
        }
        // A redirect may not lead somewhere a request may not go.
        self.allowed(resp.url().as_str())?;
        let kind = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
        let bytes = &bytes[..bytes.len().min(MAX_BYTES)];
        if kind.contains("pdf") || bytes.starts_with(b"%PDF") {
            let text = pdf_text(bytes)
                .await
                .ok_or("a PDF, and pdftotext is not installed: read the paper's abstract page instead")?;
            return Ok(Page {
                url: u.to_string(),
                title: String::new(),
                text: clip(&text, MAX_TEXT),
                links: Vec::new(),
                via: "pdf",
            });
        }
        let html = String::from_utf8_lossy(bytes);
        let (title, text, links) = if kind.contains("html") || html.trim_start().starts_with('<') {
            html_to_text(&html, &u)
        } else {
            (String::new(), html.to_string(), Vec::new())
        };
        Ok(Page {
            url: u.to_string(),
            title,
            text: clip(&text, MAX_TEXT),
            links,
            via: "fetch",
        })
    }

    /// Renders a page in a headless browser (for pages that build themselves with JavaScript),
    /// else reads it plainly.
    pub async fn browse(&self, url: &str) -> Result<Page, String> {
        let u = self.allowed(url)?;
        let Some(browser) = &self.browser else {
            return self.fetch(url).await;
        };
        // The browser resolves names itself: the page's own name is checked here first.
        if !self.allow_local
            && let Some(host) = u.host_str()
            && host.parse::<IpAddr>().is_err()
        {
            use reqwest::dns::Resolve as _;
            let name: reqwest::dns::Name = host.parse().map_err(|_| format!("{host} is not a host name"))?;
            // Only whether it resolves publicly matters; the browser connects on its own.
            let _public = PublicOnly.resolve(name).await.map_err(|e| e.to_string())?;
        }
        let profile = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut cmd = tokio::process::Command::new(browser);
        cmd.args([
            "--headless=new",
            "--disable-gpu",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--mute-audio",
            "--disable-background-networking",
            "--disable-component-update",
            "--disable-sync",
            "--virtual-time-budget=8000",
            "--dump-dom",
        ])
        .arg(format!("--user-data-dir={}", profile.path().display()))
        .arg(u.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
        // Chromium refuses to run as root without this; elsewhere its sandbox stays on.
        #[cfg(unix)]
        if is_root() {
            cmd.arg("--no-sandbox");
        }
        // A browser that hangs or fails leaves the plain read.
        let html = match tokio::time::timeout(Duration::from_secs(40), cmd.output()).await {
            Ok(Ok(out)) => String::from_utf8_lossy(&out.stdout).to_string(),
            Ok(Err(e)) => {
                tracing::info!("could not start the browser: {e}");
                String::new()
            }
            Err(_) => {
                tracing::info!("the browser took longer than 40 s");
                String::new()
            }
        };
        if html.trim().is_empty() {
            return self.fetch(url).await;
        }
        let (title, text, links) = html_to_text(&html, &u);
        Ok(Page {
            url: u.to_string(),
            title,
            text: clip(&text, MAX_TEXT),
            links,
            via: "browser",
        })
    }
}

#[cfg(unix)]
fn is_root() -> bool {
    std::env::var("USER").is_ok_and(|u| u == "root") || std::env::var("HOME").is_ok_and(|h| h == "/root")
}

/// BRAIN's own site.
fn brain(host: &str) -> bool {
    BLOCKED
        .iter()
        .any(|b| host == *b || host.ends_with(&format!(".{b}")))
}

/// A host on this computer or a private network.
fn local(host: &str) -> bool {
    let h = host.trim_matches(['[', ']']);
    if h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local") || h.ends_with(".internal") {
        return true;
    }
    h.parse::<IpAddr>().is_ok_and(local_ip)
}

/// An address on this computer or a private network (IPv4 inside IPv6 included).
fn local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.octets()[0] == 0
                // Carrier-grade NAT, 100.64.0.0/10.
                || (ip.octets()[0] == 100 && (ip.octets()[1] & 0xc0) == 64)
        }
        IpAddr::V6(ip) => {
            ip.to_ipv4_mapped().is_some_and(|v4| local_ip(IpAddr::V4(v4)))
                || ip.is_loopback()
                || ip.is_unspecified()
                || (ip.segments()[0] & 0xfe00) == 0xfc00
                || (ip.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

/// Resolves names the system's way, keeping only public addresses.
struct PublicOnly;

impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let found: Vec<std::net::SocketAddr> =
                tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            let public: Vec<std::net::SocketAddr> = found.into_iter().filter(|a| !local_ip(a.ip())).collect();
            if public.is_empty() {
                return Err(format!("{host} is on this computer or a private network: never read").into());
            }
            Ok(Box::new(public.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// The first browser found: `PITWALL_BROWSER`, then Chrome's headless shell (made for this, and
/// the quickest), then Chromium-family browsers on the `PATH` or in their usual places.
pub fn find_browser() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("PITWALL_BROWSER").map(PathBuf::from)
        && p.exists()
    {
        return Some(p);
    }
    let on_path = |names: &[&str]| -> Option<PathBuf> {
        let path = std::env::var_os("PATH")?;
        for dir in std::env::split_paths(&path) {
            for n in names {
                for candidate in [dir.join(n), dir.join(format!("{n}.exe"))] {
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
        None
    };
    if let Some(p) = on_path(&["chrome-headless-shell", "headless_shell"]) {
        return Some(p);
    }
    // Playwright's headless shell (where a developer or a container keeps it).
    let playwright = [
        std::env::var_os("PLAYWRIGHT_BROWSERS_PATH").map(PathBuf::from),
        Some(PathBuf::from("/opt/pw-browsers")),
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache/ms-playwright")),
    ];
    for root in playwright.into_iter().flatten() {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        dirs.sort();
        for d in dirs.iter().rev() {
            let name = d.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.starts_with("chromium_headless_shell-") {
                for exe in [
                    "chrome-headless-shell-linux64/chrome-headless-shell",
                    "chrome-linux/headless_shell",
                ] {
                    if d.join(exe).is_file() {
                        return Some(d.join(exe));
                    }
                }
            }
        }
    }
    if let Some(p) = on_path(&[
        "chromium",
        "chromium-browser",
        "google-chrome",
        "google-chrome-stable",
        "microsoft-edge",
        "microsoft-edge-stable",
        "brave",
        "brave-browser",
    ]) {
        return Some(p);
    }
    let usual = [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
        "C:\\Program Files (x86)\\Google\\Chrome\\Application\\chrome.exe",
        "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
        "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe",
    ];
    usual.iter().map(PathBuf::from).find(|p| p.is_file())
}

/// Whether `pdftotext` (poppler) is installed, so PDFs can be read.
pub fn has_pdftotext() -> bool {
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path)
            .any(|d| d.join("pdftotext").is_file() || d.join("pdftotext.exe").is_file())
    })
}

/// A PDF's text through `pdftotext` (poppler), when it is installed.
async fn pdf_text(bytes: &[u8]) -> Option<String> {
    use tokio::io::AsyncWriteExt;
    let mut child = tokio::process::Command::new("pdftotext")
        .args(["-layout", "-q", "-", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let input = bytes.to_vec();
    tokio::spawn(async move {
        let _ = stdin.write_all(&input).await;
    });
    let out = tokio::time::timeout(Duration::from_secs(30), child.wait_with_output())
        .await
        .ok()?
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    (!text.trim().is_empty()).then_some(text)
}

/// At most `max` characters, cut at a word.
pub fn clip(text: &str, max: usize) -> String {
    let t = text.trim();
    if t.chars().count() <= max {
        return t.to_string();
    }
    let cut: String = t.chars().take(max).collect();
    let end = cut.rfind(char::is_whitespace).unwrap_or(cut.len());
    format!("{}…", &cut[..end])
}

/// An HTML page as (title, text, links): scripts, styles and markup dropped, block elements as
/// line breaks, entities decoded, blank lines collapsed.
pub fn html_to_text(html: &str, base: &Url) -> (String, String, Vec<String>) {
    let lower = html.to_ascii_lowercase();
    let title = lower
        .find("<title")
        .and_then(|i| lower[i..].find('>').map(|j| i + j + 1))
        .and_then(|start| {
            lower[start..]
                .find("</title>")
                .map(|end| decode(&html[start..start + end]))
        })
        .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default();
    let mut text = String::with_capacity(html.len() / 3);
    let mut links = Vec::new();
    let bytes = html.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let Some(close) = html[i..].find('>') else {
                break;
            };
            let tag = &lower[i + 1..i + close];
            let name: String = tag
                .trim_start_matches('/')
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect();
            // Skip what is not text, with its content.
            if !tag.starts_with('/')
                && ["script", "style", "noscript", "svg", "template", "head"].contains(&name.as_str())
            {
                let end = format!("</{name}");
                match lower[i..].find(&end) {
                    Some(j) => {
                        i += j;
                        if let Some(k) = html[i..].find('>') {
                            i += k + 1;
                        } else {
                            break;
                        }
                        continue;
                    }
                    None => break,
                }
            }
            if name == "a"
                && links.len() < 30
                && let Some(h) = tag.find("href=")
            {
                let rest = &html[i + 1 + h + 5..i + close];
                let quote = rest.chars().next().unwrap_or(' ');
                let href: String = if quote == '"' || quote == '\'' {
                    rest[1..].split(quote).next().unwrap_or("").to_string()
                } else {
                    rest.split_whitespace().next().unwrap_or("").to_string()
                };
                if let Ok(abs) = base.join(&decode(&href))
                    && matches!(abs.scheme(), "http" | "https")
                {
                    let s = abs.to_string();
                    if !links.contains(&s) {
                        links.push(s);
                    }
                }
            }
            if [
                "p",
                "div",
                "br",
                "li",
                "tr",
                "h1",
                "h2",
                "h3",
                "h4",
                "h5",
                "h6",
                "section",
                "article",
                "blockquote",
                "table",
                "ul",
                "ol",
                "header",
                "footer",
                "pre",
            ]
            .contains(&name.as_str())
            {
                text.push('\n');
            } else if ["td", "th"].contains(&name.as_str()) {
                text.push(' ');
            }
            i += close + 1;
        } else {
            let next = html[i..].find('<').map_or(html.len(), |j| i + j);
            text.push_str(&decode(&html[i..next]));
            i = next;
        }
    }
    let lines: Vec<String> = text
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect();
    (title, lines.join("\n"), links)
}

/// HTML entities (named common ones and numeric).
fn decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(end) = tail[..tail.len().min(12)].find(';') else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let entity = &tail[1..end];
        let ch = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            "ndash" => Some('–'),
            "mdash" => Some('—'),
            e if e.starts_with("#x") || e.starts_with("#X") => {
                u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32)
            }
            e if e.starts_with('#') => e[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// arXiv's Atom feed as papers.
fn parse_arxiv(xml: &str) -> Vec<Paper> {
    let tag = |block: &str, name: &str| -> Option<String> {
        let open = format!("<{name}");
        let start = block.find(&open)?;
        let after = start + block[start..].find('>')? + 1;
        let end = after + block[after..].find(&format!("</{name}>"))?;
        Some(
            decode(block[after..end].trim())
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
        )
    };
    xml.split("<entry>")
        .skip(1)
        .filter_map(|entry| {
            let entry = entry.split("</entry>").next()?;
            let authors = entry
                .split("<author>")
                .skip(1)
                .filter_map(|a| tag(a, "name"))
                .take(6)
                .collect();
            Some(Paper {
                title: tag(entry, "title")?,
                authors,
                year: tag(entry, "published").and_then(|p| p.get(..4).and_then(|y| y.parse().ok())),
                url: tag(entry, "id")?,
                summary: clip(&tag(entry, "summary").unwrap_or_default(), 1_500),
                source: "arxiv",
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_read_as_text_and_guarded() {
        let base = Url::parse("https://example.org/papers/").unwrap();
        let (title, text, links) = html_to_text(
            "<html><head><title>On  Momentum &amp; Reversal</title><style>p{}</style></head><body>\
             <script>var x = '<p>no</p>';</script><h1>Abstract</h1><p>Stocks that fell&nbsp;rebound \
             &#8212; within a week.</p><a href=\"/pdf/1\">PDF</a> <a href='https://other.org/x'>x</a></body></html>",
            &base,
        );
        assert_eq!(title, "On Momentum & Reversal");
        assert_eq!(text, "Abstract\nStocks that fell rebound — within a week.\nPDF x");
        assert_eq!(links, ["https://example.org/pdf/1", "https://other.org/x"]);
        let web = Web::new();
        assert!(web.allowed("https://arxiv.org/abs/1234").is_ok());
        assert!(web.allowed("http://localhost:8080/").is_err());
        assert!(web.allowed("http://192.168.1.10/").is_err());
        assert!(web.allowed("http://[::1]/").is_err());
        assert!(web.allowed("file:///etc/passwd").is_err());
        assert!(
            web.allowed("https://platform.worldquantbrain.com/alpha/x")
                .is_err()
        );
        assert!(
            web.allowed("http://[::ffff:10.0.0.1]/").is_err(),
            "IPv4 inside IPv6"
        );
        assert!(web.allowed("http://100.100.1.1/").is_err(), "carrier-grade NAT");
        assert!(web.allowed("http://8.8.8.8/").is_ok());
        assert_eq!(clip("one two three", 7), "one…");
    }

    #[tokio::test]
    async fn names_on_this_computer_are_refused_when_resolved() {
        use reqwest::dns::Resolve as _;
        let name: reqwest::dns::Name = "localhost".parse().unwrap();
        let err = PublicOnly
            .resolve(name)
            .await
            .err()
            .expect("localhost resolves to a loopback address");
        assert!(err.to_string().contains("never read"), "{err}");
    }

    #[tokio::test]
    async fn a_page_that_builds_itself_is_read_in_the_browser() {
        let Some(browser) = find_browser() else {
            eprintln!("no browser on this computer: skipped");
            return;
        };
        let app = axum::Router::new().route(
            "/app",
            axum::routing::get(|| async {
                axum::response::Html(
                    "<html><head><title>App</title></head><body><div id=x></div>\
                     <script>document.getElementById('x').textContent = 'Built by its script';</script></body></html>",
                )
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let web = Web::for_tests("http://unused").with_browser(Some(browser));
        let url = format!("http://{addr}/app");
        let plain = web.fetch(&url).await.unwrap();
        assert!(!plain.text.contains("Built by its script"), "{plain:?}");
        let page = web.browse(&url).await.unwrap();
        assert_eq!((page.via, page.title.as_str()), ("browser", "App"), "{page:?}");
        assert!(page.text.contains("Built by its script"), "{page:?}");
    }

    #[test]
    fn arxiv_feeds_are_read() {
        let xml = "<feed><entry><id>http://arxiv.org/abs/2101.00001v1</id><published>2021-01-02T00:00:00Z</published>\
                   <title>Short-Term\n  Reversal in Equity Returns</title><summary>We find that &lt;b&gt;losers\
                   </summary><author><name>A. Author</name></author><author><name>B. Author</name></author></entry></feed>";
        let p = parse_arxiv(xml);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].title, "Short-Term Reversal in Equity Returns");
        assert_eq!(p[0].year, Some(2021));
        assert_eq!(p[0].authors, ["A. Author", "B. Author"]);
        assert_eq!(p[0].summary, "We find that <b>losers");
    }
}
