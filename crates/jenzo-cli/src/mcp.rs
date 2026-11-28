//! Safe, opt-in Model Context Protocol (`MCP`, JSON-RPC 2.0 over stdio) server (`jdm mcp`).
//!
//! Security boundaries:
//! - Every operation delegates to JDM's localhost Scoped Local API (`127.0.0.1`) using the
//!   caller-supplied scoped Bearer token (`JENZO_API_TOKEN` or owner-only `api.json`).
//! - Never exposes cookies, credentials, Hugging Face tokens, proxy passwords, shell execution,
//!   or arbitrary filesystem read/write tools.
//! - Enforces a `1 MiB` maximum JSON-RPC line cap on stdin.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use url::Url;

use crate::client::ApiClient;

const PROTOCOL_VERSION: &str = "2024-11-05";
const MAX_LINE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Serialize)]
struct JsonRpcResponse {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<JsonRpcError>,
}

#[derive(Debug, Serialize)]
struct JsonRpcError {
    code: i32,
    message: String,
}

impl JsonRpcResponse {
    fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: Some(result),
            error: None,
        }
    }

    fn err(id: Value, code: i32, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(JsonRpcError {
                code,
                message: message.into(),
            }),
        }
    }
}

/// Tool catalog exposed to AI agents (strictly excludes credentials, cookies, settings, and shell).
pub fn tool_definitions() -> Value {
    json!([
        {
            "name": "jdm_get_stats",
            "description": "Get aggregate Jenzo Download Manager transfer statistics (counts, speed, bytes).",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "jdm_list_downloads",
            "description": "List downloads with sanitized metadata (no cookies, passwords, or private headers).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "status": {
                        "type": "string",
                        "enum": ["all", "active", "paused", "completed", "failed"],
                        "description": "Optional status filter"
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "jdm_add_download",
            "description": "Queue an HTTP(S), FTP(S), or Magnet download in JDM (requires downloads:write scope).",
            "inputSchema": {
                "type": "object",
                "required": ["url"],
                "properties": {
                    "url": { "type": "string", "description": "HTTP(S), FTP(S), or magnet URL" },
                    "fileName": { "type": "string", "description": "Optional sanitized filename override" },
                    "checksum": { "type": "string", "description": "Optional <algo>:<hex> checksum (blake3, sha512, sha256)" },
                    "queueId": { "type": "string", "description": "Optional target queue ID" },
                    "start": { "type": "boolean", "description": "Start immediately (default true)" }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "jdm_pause_download",
            "description": "Pause a running download by ID (requires downloads:write scope).",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } },
                "additionalProperties": false
            }
        },
        {
            "name": "jdm_resume_download",
            "description": "Resume a paused download by ID (requires downloads:write scope).",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } },
                "additionalProperties": false
            }
        },
        {
            "name": "jdm_list_queues",
            "description": "List configured download queues and their schedules.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "jdm_inspect_ai_model",
            "description": "Inspect AI model weights, checksums, and RAM/VRAM fit from Ollama Registry or GitHub Releases (data-only; requires models scope).",
            "inputSchema": {
                "type": "object",
                "required": ["provider", "ref"],
                "properties": {
                    "provider": { "type": "string", "enum": ["ollama", "github"] },
                    "ref": { "type": "string", "description": "e.g. 'qwen2.5:7b-instruct-q4_K_M' or 'owner/repo'" }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "jdm_scan_local_models",
            "description": "Scan JDM's configured local AI models directory read-only for .gguf/.safetensors/.onnx weights.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "hashes": { "type": "boolean", "description": "Compute BLAKE3 hashes for duplicate detection (default false)" }
                },
                "additionalProperties": false
            }
        }
    ])
}

/// Dispatches one JSON-RPC 2.0 MCP message; returns `None` for notifications (no `id`).
///
/// `initialize`, `ping`, and `tools/list` always succeed without requiring JDM's Local API to be
/// running yet; `client_provider` is invoked lazily only when executing `tools/call`.
pub async fn handle_rpc_line<F>(client_provider: F, line: &str) -> Option<String>
where
    F: FnOnce() -> Result<ApiClient>,
{
    if line.len() > MAX_LINE_BYTES {
        let resp =
            JsonRpcResponse::err(Value::Null, -32600, "JSON-RPC payload exceeds 1 MiB limit");
        return serde_json::to_string(&resp).ok();
    }
    let req: JsonRpcRequest = match serde_json::from_str(line) {
        Ok(r) => r,
        Err(e) => {
            let resp = JsonRpcResponse::err(Value::Null, -32700, format!("Parse error: {e}"));
            return serde_json::to_string(&resp).ok();
        }
    };
    let id = req.id?;

    let response = match req.method.as_str() {
        "initialize" => JsonRpcResponse::ok(
            id,
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "jenzo-download-manager-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
        ),
        "ping" => JsonRpcResponse::ok(id, json!({})),
        "tools/list" => JsonRpcResponse::ok(id, json!({ "tools": tool_definitions() })),
        "tools/call" => {
            let name = req.params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = req
                .params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let outcome = match client_provider() {
                Ok(client) => execute_tool(&client, name, &args).await,
                Err(e) => Err(format!("{e:#}")),
            };
            match outcome {
                Ok(data) => JsonRpcResponse::ok(
                    id,
                    json!({
                        "content": [{
                            "type": "text",
                            "text": serde_json::to_string_pretty(&data).unwrap_or_default()
                        }],
                        "isError": false
                    }),
                ),
                Err(msg) => JsonRpcResponse::ok(
                    id,
                    json!({
                        "content": [{ "type": "text", "text": msg }],
                        "isError": true
                    }),
                ),
            }
        }
        other => JsonRpcResponse::err(id, -32601, format!("Method not found: {other}")),
    };
    serde_json::to_string(&response).ok()
}

async fn execute_tool(client: &ApiClient, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "jdm_get_stats" => client
            .get_json("/api/v1/stats")
            .await
            .map_err(|e| e.to_string()),
        "jdm_list_downloads" => {
            let status = args.get("status").and_then(Value::as_str).unwrap_or("all");
            let path = format!("/api/v1/downloads?status={}", url_encode(status));
            client.get_json(&path).await.map_err(|e| e.to_string())
        }
        "jdm_add_download" => {
            let raw_url = args
                .get("url")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "Missing required argument 'url'".to_string())?;
            validate_safe_download_url(raw_url)?;
            let body = json!({
                "url": raw_url,
                "fileName": args.get("fileName").and_then(Value::as_str),
                "checksum": args.get("checksum").and_then(Value::as_str),
                "queueId": args.get("queueId").and_then(Value::as_str),
                "start": args.get("start").and_then(Value::as_bool).unwrap_or(true),
            });
            client
                .post_json("/api/v1/downloads", &body)
                .await
                .map_err(|e| e.to_string())
        }
        "jdm_pause_download" => {
            let id = require_id(args)?;
            client
                .post_json(
                    &format!("/api/v1/downloads/{}/pause", url_encode(&id)),
                    &json!({}),
                )
                .await
                .map_err(|e| e.to_string())
        }
        "jdm_resume_download" => {
            let id = require_id(args)?;
            client
                .post_json(
                    &format!("/api/v1/downloads/{}/resume", url_encode(&id)),
                    &json!({}),
                )
                .await
                .map_err(|e| e.to_string())
        }
        "jdm_list_queues" => client
            .get_json("/api/v1/queues")
            .await
            .map_err(|e| e.to_string()),
        "jdm_inspect_ai_model" => {
            let provider = args
                .get("provider")
                .and_then(Value::as_str)
                .ok_or_else(|| "Missing required argument 'provider'".to_string())?;
            let model_ref = args
                .get("ref")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "Missing required argument 'ref'".to_string())?;
            let endpoint = match provider {
                "ollama" => format!("/api/v1/models/ollama?ref={}", url_encode(model_ref)),
                "github" => format!("/api/v1/models/github?ref={}", url_encode(model_ref)),
                other => {
                    return Err(format!(
                        "Unsupported provider '{other}' (expected ollama or github)"
                    ));
                }
            };
            client.get_json(&endpoint).await.map_err(|e| e.to_string())
        }
        "jdm_scan_local_models" => {
            let hashes = args.get("hashes").and_then(Value::as_bool).unwrap_or(false);
            client
                .get_json(&format!("/api/v1/models/local?hashes={hashes}"))
                .await
                .map_err(|e| e.to_string())
        }
        other => Err(format!("Unknown MCP tool: {other}")),
    }
}

fn require_id(args: &Value) -> Result<String, String> {
    let id = args
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains('/') && !s.contains(".."))
        .ok_or_else(|| "Missing or invalid 'id'".to_string())?;
    Ok(id.to_string())
}

fn validate_safe_download_url(raw: &str) -> Result<(), String> {
    if raw.starts_with("magnet:?") {
        return Ok(());
    }
    let parsed = Url::parse(raw).map_err(|e| format!("Invalid URL: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https" | "ftp" | "ftps") {
        return Err(format!(
            "Blocked URL scheme '{}': only http, https, ftp, ftps, and magnet are permitted",
            parsed.scheme()
        ));
    }
    Ok(())
}

fn url_encode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// Runs the newline-delimited JSON-RPC 2.0 MCP loop on stdin/stdout until EOF.
pub async fn run_stdio_server(api_url: Option<String>, token: Option<String>) -> Result<()> {
    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut reader = BufReader::new(stdin);
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line).await?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(reply) = handle_rpc_line(
            || ApiClient::connect(api_url.as_deref(), token.as_deref()),
            trimmed,
        )
        .await
        {
            stdout.write_all(reply.as_bytes()).await?;
            stdout.write_all(b"\n").await?;
            stdout.flush().await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn mcp_handshake_lists_only_safe_tools_and_blocks_file_scheme() {
        let mk = || ApiClient::new("http://127.0.0.1:1".into(), "test-token".into());

        let init_reply = handle_rpc_line(
            mk,
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
        )
        .await
        .unwrap();
        let init: Value = serde_json::from_str(&init_reply).unwrap();
        assert_eq!(init["result"]["protocolVersion"], PROTOCOL_VERSION);

        let list_reply = handle_rpc_line(
            mk,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
        )
        .await
        .unwrap();
        let list: Value = serde_json::from_str(&list_reply).unwrap();
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 8);
        let serialized = list_reply.to_ascii_lowercase();
        for forbidden in [
            "cookie",
            "password",
            "shell",
            "exec",
            "antivirus",
            "settings",
        ] {
            assert!(
                !tools
                    .iter()
                    .any(|t| t["name"].as_str().unwrap_or("").contains(forbidden)),
                "MCP must never expose dangerous tool matching '{forbidden}': {serialized}"
            );
        }

        // Reject file:// URL before even hitting network.
        let bad_call = handle_rpc_line(
            mk,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"jdm_add_download","arguments":{"url":"file:///etc/passwd"}}}"#,
        )
        .await
        .unwrap();
        let bad: Value = serde_json::from_str(&bad_call).unwrap();
        assert_eq!(bad["result"]["isError"], true);
        assert!(
            bad["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("Blocked URL scheme")
        );

        // Notifications (no id) produce no reply.
        assert!(
            handle_rpc_line(
                mk,
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#
            )
            .await
            .is_none()
        );
    }
}
