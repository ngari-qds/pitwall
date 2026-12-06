//! # pw-mcp: Pitwall's Model Context Protocol server
//!
//! Outside agents (Claude Code, Claude Desktop, others) reach Pitwall's research database and the
//! Long Run engine through governed tools ([ADR-0010](../../docs/adr/0010-ship-an-mcp-server.md)):
//! read tools, and proposals that wait for your approval. Nothing here submits, starts a mission,
//! changes a budget or a rule, or deletes anything.
//!
//! The transport is newline-delimited JSON-RPC 2.0 on stdio, tools only. It serves only while the
//! BRAIN session is active (the gate), applies the AI privacy mode to what it returns, and writes
//! every call to the transmission log.

mod tools;

use std::sync::{Arc, Mutex};

use pw_ai::PrivacyMode;
use pw_auto::{AiSettings, Engine};
use pw_session::SessionManager;
use pw_store::Store;
use pw_store::oplog::AiCall;
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

pub use tools::tool_list;

/// Protocol versions this server speaks, newest first.
pub const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Pitwall is a research workbench for WorldQuant BRAIN alphas. Its tools read the researcher's \
local database (catalog, alphas, daily PnL statistics, integrity, correlations, missions, campaigns, lessons, \
Osmosis comparisons) and let you propose work: propose_mission drafts a mission the researcher reviews and \
starts; propose_candidate suggests an expression for a running campaign, simulated only after the researcher \
approves it. You cannot submit alphas, start missions, change budgets or delete anything. Multi-field alphas \
use at most two data fields; cross-dataset alphas at most two data categories. Regions, delays, universes and \
neutralizations differ between accounts: account_access lists what this one may use. Expressions may be withheld \
under the researcher's privacy mode.";

pub struct Server {
    pub(crate) store: Arc<Store>,
    pub(crate) session: Arc<SessionManager>,
    pub(crate) engine: Engine,
    pub(crate) privacy: PrivacyMode,
    client: Mutex<String>,
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

impl Server {
    pub fn new(store: Arc<Store>, session: Arc<SessionManager>, engine: Engine) -> Self {
        let privacy = AiSettings::load(&store).map(|s| s.privacy).unwrap_or_default();
        Self {
            store,
            session,
            engine,
            privacy,
            client: Mutex::new("client".into()),
        }
    }

    /// The connected agent's name, from `initialize`.
    pub fn client(&self) -> String {
        self.client.lock().map(|c| c.clone()).unwrap_or_default()
    }

    /// Handles one message; `None` for notifications (which get no reply).
    pub async fn handle(&self, line: &str) -> Option<Value> {
        let msg: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => return Some(error(Value::Null, -32700, "parse error")),
        };
        let Some(method) = msg.get("method").and_then(Value::as_str) else {
            // A response to something we never sent, or a batch (not supported since 2025-06-18).
            return msg
                .get("id")
                .map(|id| error(id.clone(), -32600, "invalid request"));
        };
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let result = match method {
            "initialize" => {
                if let Some(name) = params.pointer("/clientInfo/name").and_then(Value::as_str)
                    && let Ok(mut c) = self.client.lock()
                {
                    *c = name.chars().take(60).collect();
                }
                let asked = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let version = PROTOCOL_VERSIONS
                    .iter()
                    .find(|v| **v == asked)
                    .copied()
                    .unwrap_or(PROTOCOL_VERSIONS[0]);
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": "pitwall", "title": "Pitwall", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": INSTRUCTIONS,
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tool_list() })),
            "tools/call" => Ok(self.call(&params).await),
            m if m.starts_with("notifications/") => return None,
            _ => Err((-32601, format!("method not found: {method}"))),
        };
        let id = id?;
        Some(match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err((code, m)) => error(id, code, &m),
        })
    }

    async fn call(&self, params: &Value) -> Value {
        let name = params.get("name").and_then(Value::as_str).unwrap_or_default();
        let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
        let _ = self.store.log_ai_call(&AiCall {
            provider: "mcp".into(),
            model: self.client(),
            feature: format!("mcp.{name}"),
            input_tokens: 0,
            output_tokens: 0,
            cache_read_tokens: 0,
            cost_estimate: None,
            privacy_mode: self.privacy.as_str().into(),
            payload_preview: Some(args.to_string().chars().take(600).collect()),
            response_preview: None,
            ok: true,
        });
        let outcome = match self.privacy {
            PrivacyMode::Off => {
                Err("AI access is off in Pitwall's settings (Settings → AI & crew).".to_string())
            }
            PrivacyMode::LocalOnly => {
                Err("Pitwall is in local-only mode, so it does not serve outside agents.".to_string())
            }
            _ => match self.session.ensure_active().await {
                Err(_) => Err(
                    "Pitwall is locked or signed out; the researcher must sign in (`pitwall login`)."
                        .to_string(),
                ),
                Ok(_) => tools::call(self, name, &args).await,
            },
        };
        match outcome {
            Ok(v) => {
                let structured = if v.is_object() {
                    v.clone()
                } else {
                    json!({ "result": v })
                };
                json!({
                    "content": [{"type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default()}],
                    "structuredContent": structured,
                    "isError": false,
                })
            }
            Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
        }
    }

    /// Serves until the reader closes (the agent disconnected).
    pub async fn serve<R, W>(&self, reader: R, mut writer: W) -> std::io::Result<()>
    where
        R: AsyncBufRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let mut lines = reader.lines();
        while let Some(line) = lines.next_line().await? {
            if line.trim().is_empty() {
                continue;
            }
            if let Some(reply) = self.handle(&line).await {
                let mut out = serde_json::to_vec(&reply).unwrap_or_default();
                out.push(b'\n');
                writer.write_all(&out).await?;
                writer.flush().await?;
            }
        }
        Ok(())
    }
}
