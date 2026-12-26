//! Jenzo Download Manager CLI (`jdm`) + safe opt-in MCP server (`jdm mcp`).

mod client;
mod mcp;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use client::ApiClient;

const HELP: &str = r#"Jenzo Download Manager CLI (jdm)

USAGE:
  jdm [--api-url URL] [--token TOKEN] <command> [args...]

COMMANDS:
  usage                                         Show monthly payload bytes
  library                                       Verify local files, duplicates and checkpoints (admin)
  health                                        Check running JDM Local API health
  stats [--json]                                Show aggregate download statistics
  list [--status all|active|paused|completed|failed] [--json]
                                                List downloads
  add <url> [--dir DIR] [--name NAME] [--checksum SPEC] [--queue ID] [--mirror URL]... [--later] [--json]
                                                Add a download URL (HTTP/HTTPS/FTP/FTPS/Magnet)
  metalink <file.meta4> [--dir DIR] [--later] [--json]
                                                Import a Metalink v3/v4 XML file
  pause <id>                                    Pause a download
  resume <id>                                   Resume a download
  remove <id> [--delete-file]                   Remove a download
  queue list | start <id> | stop <id>           Inspect or control queues
  model ollama <ref> [--download] [--dir DIR] [--json]
                                                Inspect/download Ollama Registry model
  model github <owner/repo[@tag]> [--download] [--dir DIR] [--json]
                                                Inspect/download GitHub Release AI model
  model local [--hashes] [--json]               Scan local AI models library read-only
  automation logs [--json] | poll-rss           View automation history or poll RSS feeds
  openapi                                       Print OpenAPI 3.1.0 JSON specification
  mcp                                           Run safe MCP (JSON-RPC 2.0 stdio) server
"#;

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("jdm: {e:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        println!("{HELP}");
        return Ok(());
    }
    if matches!(args[0].as_str(), "-V" | "--version") {
        println!("jdm {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    let mut api_url: Option<String> = None;
    let mut token: Option<String> = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--api-url" => {
                api_url = Some(
                    args.get(i + 1)
                        .ok_or_else(|| anyhow!("--api-url requires a value"))?
                        .clone(),
                );
                args.drain(i..=i + 1);
            }
            "--token" => {
                token = Some(
                    args.get(i + 1)
                        .ok_or_else(|| anyhow!("--token requires a value"))?
                        .clone(),
                );
                args.drain(i..=i + 1);
            }
            _ => i += 1,
        }
    }
    if args.is_empty() {
        println!("{HELP}");
        return Ok(());
    }

    let cmd = args[0].as_str();
    let rest = &args[1..];
    if cmd == "mcp" {
        return mcp::run_stdio_server(api_url, token).await;
    }

    let client = ApiClient::connect(api_url.as_deref(), token.as_deref())?;

    match cmd {
        "library" | "usage" => {
            let data: Value = client.get_json(&format!("/api/v1/{cmd}")).await?;
            println!("{}", serde_json::to_string_pretty(&data)?);
            Ok(())
        }
        "health" => {
            let v: Value = client.get_json("/api/v1/health").await?;
            println!("{}", serde_json::to_string_pretty(&v)?);
            Ok(())
        }
        "openapi" => {
            let v: Value = client.get_json("/api/v1/openapi.json").await?;
            println!("{}", serde_json::to_string_pretty(&v)?);
            Ok(())
        }
        "stats" => {
            let as_json = rest.iter().any(|a| a == "--json");
            let v: Value = client.get_json("/api/v1/stats").await?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else {
                println!(
                    "JDM {} | total={} active={} paused={} completed={} failed={} speed={}/s downloaded={}",
                    v["version"].as_str().unwrap_or("?"),
                    v["totalItems"].as_u64().unwrap_or(0),
                    v["activeItems"].as_u64().unwrap_or(0),
                    v["pausedItems"].as_u64().unwrap_or(0),
                    v["completedItems"].as_u64().unwrap_or(0),
                    v["failedItems"].as_u64().unwrap_or(0),
                    human_bytes(v["totalSpeedBps"].as_u64().unwrap_or(0)),
                    human_bytes(v["totalDownloadedBytes"].as_u64().unwrap_or(0)),
                );
            }
            Ok(())
        }
        "list" => {
            let mut status = "all".to_string();
            let mut as_json = false;
            let mut k = 0;
            while k < rest.len() {
                match rest[k].as_str() {
                    "--status" => {
                        status = rest
                            .get(k + 1)
                            .ok_or_else(|| anyhow!("--status needs a value"))?
                            .clone();
                        k += 2;
                    }
                    "--json" => {
                        as_json = true;
                        k += 1;
                    }
                    other => return Err(anyhow!("unknown flag: {other}")),
                }
            }
            let items: Vec<Value> = client
                .get_json(&format!("/api/v1/downloads?status={}", url_enc(&status)))
                .await?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&items)?);
            } else if items.is_empty() {
                println!("(no downloads)");
            } else {
                for it in items {
                    println!(
                        "{}  [{:<11}]  {:>10} / {:<10}  {}/s  {}",
                        it["id"].as_str().unwrap_or(""),
                        it["status"].as_str().unwrap_or(""),
                        human_bytes(it["downloaded"].as_u64().unwrap_or(0)),
                        it["size"]
                            .as_u64()
                            .map(human_bytes)
                            .unwrap_or_else(|| "?".into()),
                        human_bytes(it["speed"].as_u64().unwrap_or(0)),
                        it["fileName"].as_str().unwrap_or(""),
                    );
                }
            }
            Ok(())
        }
        "add" => {
            let url = rest
                .first()
                .ok_or_else(|| anyhow!("usage: jdm add <url> [options]"))?
                .clone();
            let mut save_dir: Option<PathBuf> = None;
            let mut file_name: Option<String> = None;
            let mut checksum: Option<String> = None;
            let mut queue_id: Option<String> = None;
            let mut mirrors: Vec<String> = Vec::new();
            let mut start = true;
            let mut as_json = false;
            let mut k = 1;
            while k < rest.len() {
                match rest[k].as_str() {
                    "--dir" | "-o" => {
                        save_dir = Some(PathBuf::from(
                            rest.get(k + 1)
                                .ok_or_else(|| anyhow!("--dir needs a path"))?,
                        ));
                        k += 2;
                    }
                    "--name" => {
                        file_name = Some(
                            rest.get(k + 1)
                                .ok_or_else(|| anyhow!("--name needs a value"))?
                                .clone(),
                        );
                        k += 2;
                    }
                    "--checksum" => {
                        checksum = Some(
                            rest.get(k + 1)
                                .ok_or_else(|| anyhow!("--checksum needs <algo>:<hex>"))?
                                .clone(),
                        );
                        k += 2;
                    }
                    "--queue" => {
                        queue_id = Some(
                            rest.get(k + 1)
                                .ok_or_else(|| anyhow!("--queue needs an ID"))?
                                .clone(),
                        );
                        k += 2;
                    }
                    "--mirror" => {
                        mirrors.push(
                            rest.get(k + 1)
                                .ok_or_else(|| anyhow!("--mirror needs a URL"))?
                                .clone(),
                        );
                        k += 2;
                    }
                    "--later" => {
                        start = false;
                        k += 1;
                    }
                    "--json" => {
                        as_json = true;
                        k += 1;
                    }
                    other => return Err(anyhow!("unknown option: {other}")),
                }
            }
            let added: Value = client
                .post_json(
                    "/api/v1/downloads",
                    &json!({
                        "url": url,
                        "saveDir": save_dir,
                        "fileName": file_name,
                        "checksum": checksum,
                        "queueId": queue_id,
                        "mirrors": mirrors,
                        "start": start,
                    }),
                )
                .await?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&added)?);
            } else {
                println!(
                    "Added {} ({})",
                    added["id"].as_str().unwrap_or(""),
                    added["fileName"].as_str().unwrap_or("")
                );
            }
            Ok(())
        }
        "metalink" => {
            let file = rest
                .first()
                .ok_or_else(|| anyhow!("usage: jdm metalink <file.meta4> [--dir DIR] [--later]"))?;
            let xml = std::fs::read_to_string(file)?;
            let mut save_dir: Option<PathBuf> = None;
            let mut start = true;
            let mut as_json = false;
            let mut k = 1;
            while k < rest.len() {
                match rest[k].as_str() {
                    "--dir" | "-o" => {
                        save_dir = Some(PathBuf::from(
                            rest.get(k + 1)
                                .ok_or_else(|| anyhow!("--dir needs a path"))?,
                        ));
                        k += 2;
                    }
                    "--later" => {
                        start = false;
                        k += 1;
                    }
                    "--json" => {
                        as_json = true;
                        k += 1;
                    }
                    other => return Err(anyhow!("unknown option: {other}")),
                }
            }
            let added: Vec<Value> = client
                .post_json(
                    "/api/v1/downloads/metalink",
                    &json!({ "xml": xml, "saveDir": save_dir, "start": start }),
                )
                .await?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&added)?);
            } else {
                println!("Imported {} Metalink file(s)", added.len());
            }
            Ok(())
        }
        "pause" => {
            let id = rest
                .first()
                .ok_or_else(|| anyhow!("usage: jdm pause <id>"))?;
            let _: Value = client
                .post_json(
                    &format!("/api/v1/downloads/{}/pause", url_enc(id)),
                    &json!({}),
                )
                .await?;
            println!("Paused {id}");
            Ok(())
        }
        "resume" => {
            let id = rest
                .first()
                .ok_or_else(|| anyhow!("usage: jdm resume <id>"))?;
            let _: Value = client
                .post_json(
                    &format!("/api/v1/downloads/{}/resume", url_enc(id)),
                    &json!({}),
                )
                .await?;
            println!("Resumed {id}");
            Ok(())
        }
        "remove" => {
            let id = rest
                .first()
                .ok_or_else(|| anyhow!("usage: jdm remove <id> [--delete-file]"))?;
            let del = rest.iter().any(|a| a == "--delete-file");
            let _: Value = client
                .delete_json(&format!(
                    "/api/v1/downloads/{}?deleteFile={del}",
                    url_enc(id)
                ))
                .await?;
            println!("Removed {id}");
            Ok(())
        }
        "queue" => match rest.first().map(String::as_str) {
            Some("list") | None => {
                let qs: Vec<Value> = client.get_json("/api/v1/queues").await?;
                for q in qs {
                    println!(
                        "{}  {:<18}  running={}  max_concurrent={}",
                        q["id"].as_str().unwrap_or(""),
                        q["name"].as_str().unwrap_or(""),
                        q["running"].as_bool().unwrap_or(false),
                        q["maxConcurrent"].as_u64().unwrap_or(1),
                    );
                }
                Ok(())
            }
            Some("start") => {
                let id = rest
                    .get(1)
                    .ok_or_else(|| anyhow!("usage: jdm queue start <id>"))?;
                let _: Value = client
                    .post_json(&format!("/api/v1/queues/{}/start", url_enc(id)), &json!({}))
                    .await?;
                println!("Started queue {id}");
                Ok(())
            }
            Some("stop") => {
                let id = rest
                    .get(1)
                    .ok_or_else(|| anyhow!("usage: jdm queue stop <id>"))?;
                let _: Value = client
                    .post_json(&format!("/api/v1/queues/{}/stop", url_enc(id)), &json!({}))
                    .await?;
                println!("Stopped queue {id}");
                Ok(())
            }
            Some(other) => Err(anyhow!("unknown queue subcommand: {other}")),
        },
        "model" => match rest.first().map(String::as_str) {
            Some(provider @ ("ollama" | "github")) => {
                let target = rest.get(1).ok_or_else(|| {
                    anyhow!("usage: jdm model {provider} <ref> [--download] [--dir DIR] [--json]")
                })?;
                let download = rest.iter().any(|a| a == "--download");
                let as_json = rest.iter().any(|a| a == "--json");
                let save_dir = rest
                    .windows(2)
                    .find(|w| w[0] == "--dir")
                    .map(|w| PathBuf::from(&w[1]));
                let info: Value = client
                    .get_json(&format!(
                        "/api/v1/models/{provider}?ref={}",
                        url_enc(target)
                    ))
                    .await?;
                if download {
                    let rec_assets: Vec<Value> = info["assets"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|a| a["recommended"].as_bool().unwrap_or(false))
                        .collect();
                    let queued: Vec<Value> = client
                        .post_json(
                            "/api/v1/models/download",
                            &json!({
                                "provider": info["provider"],
                                "id": info["id"],
                                "tag": info["tag"],
                                "assets": rec_assets,
                                "saveDir": save_dir,
                                "start": true,
                            }),
                        )
                        .await?;
                    if as_json {
                        println!("{}", serde_json::to_string_pretty(&queued)?);
                    } else {
                        println!("Queued {} model asset(s) for {}", queued.len(), target);
                    }
                } else if as_json {
                    println!("{}", serde_json::to_string_pretty(&info)?);
                } else {
                    println!(
                        "{} ({}) — total {}, est. RAM/VRAM ~{} GB",
                        info["title"].as_str().unwrap_or(target),
                        provider,
                        human_bytes(info["totalBytes"].as_u64().unwrap_or(0)),
                        info["memoryFit"]["recommendedVramGb"].as_u64().unwrap_or(0),
                    );
                    if let Some(assets) = info["assets"].as_array() {
                        for a in assets {
                            let mark = if a["recommended"].as_bool().unwrap_or(false) {
                                "*"
                            } else {
                                " "
                            };
                            println!(
                                "  {mark} {:<10} {:>10}  {}",
                                a["role"].as_str().unwrap_or(""),
                                a["size"]
                                    .as_u64()
                                    .map(human_bytes)
                                    .unwrap_or_else(|| "?".into()),
                                a["name"].as_str().unwrap_or(""),
                            );
                        }
                    }
                }
                Ok(())
            }
            Some("local") => {
                let hashes = rest.iter().any(|a| a == "--hashes");
                let as_json = rest.iter().any(|a| a == "--json");
                let report: Value = client
                    .get_json(&format!("/api/v1/models/local?hashes={hashes}"))
                    .await?;
                if as_json {
                    println!("{}", serde_json::to_string_pretty(&report)?);
                } else {
                    let count = report["files"].as_array().map_or(0, Vec::len);
                    let dups = report["duplicateGroups"].as_array().map_or(0, Vec::len);
                    println!(
                        "Local models in {}: {} file(s), total {}, duplicate groups: {}",
                        report["root"].as_str().unwrap_or(""),
                        count,
                        human_bytes(report["totalBytes"].as_u64().unwrap_or(0)),
                        dups
                    );
                }
                Ok(())
            }
            _ => Err(anyhow!("usage: jdm model <ollama|github|local> ...")),
        },
        "automation" => match rest.first().map(String::as_str) {
            Some("logs") => {
                let as_json = rest.iter().any(|a| a == "--json");
                let logs: Vec<Value> = client.get_json("/api/v1/automation/logs").await?;
                if as_json {
                    println!("{}", serde_json::to_string_pretty(&logs)?);
                } else if logs.is_empty() {
                    println!("(no automation events recorded yet)");
                } else {
                    for l in logs {
                        println!(
                            "[{}] {:<8} {:<18} ok={} {}",
                            l["timestampMs"].as_i64().unwrap_or(0),
                            l["kind"].as_str().unwrap_or(""),
                            l["ruleName"].as_str().unwrap_or(""),
                            l["success"].as_bool().unwrap_or(false),
                            l["detail"].as_str().unwrap_or(""),
                        );
                    }
                }
                Ok(())
            }
            Some("poll-rss") => {
                let res: Value = client
                    .post_json("/api/v1/automation/rss/poll", &json!({}))
                    .await?;
                println!(
                    "RSS poll complete: queued {} item(s)",
                    res["queued"].as_u64().unwrap_or(0)
                );
                Ok(())
            }
            _ => Err(anyhow!("usage: jdm automation <logs|poll-rss>")),
        },
        other => Err(anyhow!("unknown command '{other}'. Run `jdm --help`.")),
    }
}

fn url_enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn human_bytes(b: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = b as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    format!("{v:.1} {}", UNITS[u])
}
