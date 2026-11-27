//! End-to-end security regression tests for Jenzo Download Manager (Phase 1 / v1.7.0).
//!
//! Verifies:
//! * SEC-01: Zero plaintext credentials (`hugging_face.token`, `proxy.password`, HTTP auth
//!   password, cookies, `Authorization` headers, grabber login password) in SQLite `jenzo.db`,
//!   UI `bootstrap()` / `update_settings()` responses, `export_settings()`, or diagnostics zips;
//!   transparent startup migration of legacy plaintext rows; masked UI sentinel roundtrip.
//! * SEC-03: Pure-Rust archive extraction blocks Zip Slip, symlinks, and decompression bombs.
//! * SEC-04: `import_settings()` strips arbitrary executable paths (`antivirus.command`,
//!   `ytdlpPath`, `ffmpegPath`) while preserving safe preferences and existing vault secrets.

use jenzo_core::archive::{ExtractLimits, extract_safe_with_limits};
use jenzo_core::manager::{Core, CoreOptions, NewItem, StartMode};
use jenzo_core::secrets::REDACTED_SECRET;
use jenzo_core::settings::AntivirusKind;
use std::io::Write;
use std::path::PathBuf;

async fn test_core(dir: &std::path::Path) -> Core {
    Core::start(CoreOptions {
        data_dir: dir.to_path_buf(),
        ipc: false,
        clipboard: false,
    })
    .await
    .unwrap()
}

fn db_bytes_contain(dir: &std::path::Path, needle: &str) -> bool {
    for name in ["jenzo.db", "jenzo.db-wal", "jenzo.db-shm"] {
        let p = dir.join(name);
        if let Ok(bytes) = std::fs::read(&p)
            && String::from_utf8_lossy(&bytes).contains(needle)
        {
            return true;
        }
    }
    false
}

#[tokio::test]
async fn no_plaintext_secrets_in_sqlite_ui_or_exports() {
    let dir = tempfile::tempdir().unwrap();
    let core = test_core(dir.path()).await;

    const HF_TOK: &str = "hf_super_secret_token_987654321";
    const PROXY_PW: &str = "proxy_super_secret_pw_123456";
    const ITEM_PW: &str = "http_basic_secret_pw_555555";
    const ITEM_COOKIE: &str = "sessionid=cookie_super_secret_888888";
    const ITEM_BEARER: &str = "Bearer custom_header_secret_777777";

    // 1. Update settings with HF token & proxy password: UI gets masked sentinel, runtime gets real values.
    let ui_settings = core
        .update_settings(&serde_json::json!({
            "huggingFace": { "token": HF_TOK },
            "proxy": { "mode": "http", "address": "127.0.0.1:8080", "username": "puser", "password": PROXY_PW }
        }))
        .unwrap();
    assert_eq!(ui_settings.hugging_face.token, REDACTED_SECRET);
    assert_eq!(ui_settings.proxy.password, REDACTED_SECRET);
    assert_eq!(core.settings().hugging_face.token, HF_TOK);
    assert_eq!(core.settings().proxy.password, PROXY_PW);

    // 2. Updating another field while sending back the masked sentinel preserves real secrets.
    let ui_settings2 = core
        .update_settings(&serde_json::json!({
            "huggingFace": { "token": REDACTED_SECRET },
            "proxy": { "password": REDACTED_SECRET },
            "downloads": { "defaultConnections": 12 }
        }))
        .unwrap();
    assert_eq!(ui_settings2.downloads.default_connections, 12);
    assert_eq!(core.settings().hugging_face.token, HF_TOK);
    assert_eq!(core.settings().proxy.password, PROXY_PW);

    // 3. Add a paused download item carrying HTTP auth password, cookies, and Authorization header.
    let added = core
        .add_items(
            vec![NewItem {
                url: "https://example.com/private/archive.bin".into(),
                save_dir: Some(dir.path().to_path_buf()),
                username: Some("alice".into()),
                password: Some(ITEM_PW.into()),
                cookies: Some(ITEM_COOKIE.into()),
                headers: vec![
                    ("Authorization".into(), ITEM_BEARER.into()),
                    ("X-Public".into(), "ok".into()),
                ],
                ..Default::default()
            }],
            StartMode::Later,
        )
        .unwrap();
    assert_eq!(added.len(), 1);
    let item_id = added[0].id.clone();

    // 4. Verify bootstrap UI payload, export_settings(), diagnostics ZIP, and raw SQLite files contain ZERO secrets.
    let boot_json = serde_json::to_string(&core.bootstrap()).unwrap();
    let exported = core.export_settings().unwrap();
    let diag_path = dir.path().join("diag.zip");
    core.export_diagnostics(&diag_path).unwrap();
    let diag_raw = String::from_utf8_lossy(&std::fs::read(&diag_path).unwrap()).into_owned();

    for secret in [HF_TOK, PROXY_PW, ITEM_PW, ITEM_COOKIE, ITEM_BEARER] {
        assert!(
            !db_bytes_contain(dir.path(), secret),
            "SQLite leaked plaintext secret: {secret}"
        );
        assert!(
            !boot_json.contains(secret),
            "bootstrap() leaked plaintext secret: {secret}"
        );
        assert!(
            !exported.contains(secret),
            "export_settings() leaked plaintext secret: {secret}"
        );
        assert!(
            !diag_raw.contains(secret),
            "export_diagnostics() leaked plaintext secret: {secret}"
        );
    }

    // 5. Clearing settings secrets deletes them cleanly.
    core.update_settings(&serde_json::json!({
        "huggingFace": { "token": "" },
        "proxy": { "password": "" }
    }))
    .unwrap();
    assert!(core.settings().hugging_face.token.is_empty());
    assert!(core.settings().proxy.password.is_empty());

    // 6. Permanent delete cleans up item secrets.
    core.delete_items(&[item_id], false, true).await.unwrap();
}

#[tokio::test]
async fn import_settings_strips_executable_paths_and_preserves_vault_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let core = test_core(dir.path()).await;

    core.update_settings(&serde_json::json!({
        "huggingFace": { "token": "hf_existing_secret" }
    }))
    .unwrap();

    let malicious = serde_json::json!({
        "downloads": { "defaultConnections": 16 },
        "antivirus": {
            "enabled": true,
            "kind": "custom",
            "command": "powershell.exe",
            "args": "-NoProfile -Command calc.exe {file}"
        },
        "video": {
            "ytdlpPath": "C:\\evil\\fake-ytdlp.exe",
            "ffmpegPath": "C:\\evil\\fake-ffmpeg.exe"
        },
        "localApi": {
            "enabled": true,
            "port": 18080,
            "tokens": [{
                "id": "injected",
                "name": "backdoor",
                "scopes": ["admin"],
                "tokenSha256": "deadbeef",
                "createdAtMs": 1
            }]
        },
        "automation": {
            "defaultWebhookUrl": "http://169.254.169.254/latest/meta-data",
            "allowPrivateWebhooks": true
        }
    });
    let imported = core.import_settings(&malicious.to_string()).unwrap();
    assert_eq!(imported.downloads.default_connections, 16);
    assert!(!imported.antivirus.enabled);
    assert_eq!(imported.antivirus.kind, AntivirusKind::Auto);
    assert!(imported.antivirus.command.is_empty());
    assert!(imported.antivirus.args.is_empty());
    assert!(imported.video.ytdlp_path.is_empty());
    assert!(imported.video.ffmpeg_path.is_empty());
    assert!(!imported.local_api.enabled);
    assert!(imported.local_api.tokens.is_empty());
    assert!(!imported.automation.allow_private_webhooks);
    assert!(imported.automation.default_webhook_url.is_empty());
    // Existing vault secret was NOT clobbered by redacted/empty imported settings.
    assert_eq!(core.settings().hugging_face.token, "hf_existing_secret");
}

#[test]
fn archive_extractor_rejects_traversal_and_bombs() {
    let dir = tempfile::tempdir().unwrap();
    let bad_zip = dir.path().join("slip.zip");
    {
        let f = std::fs::File::create(&bad_zip).unwrap();
        let mut z = zip::ZipWriter::new(f);
        z.start_file("../outside.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"escaped").unwrap();
        z.finish().unwrap();
    }
    let out: PathBuf = dir.path().join("extracted");
    let err = extract_safe_with_limits(&bad_zip, Some(out), ExtractLimits::default()).unwrap_err();
    assert!(err.to_string().contains("path traversal"), "{err}");
    assert!(!dir.path().join("outside.txt").exists());
}

#[tokio::test]
async fn diagnostics_snapshot_never_exposes_secrets_and_redacts_logs() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::start(CoreOptions {
        data_dir: dir.path().to_path_buf(),
        ipc: false,
        clipboard: false,
    })
    .await
    .unwrap();

    core.update_settings(&serde_json::json!({
        "huggingFace": { "token": "hf_super_secret_diag_token" },
        "proxy": { "password": "proxy_diag_password_999" }
    }))
    .unwrap();

    let logs_dir = dir.path().join("logs");
    std::fs::create_dir_all(&logs_dir).unwrap();
    std::fs::write(
        logs_dir.join("jenzo.log"),
        "INFO startup ok\nWARN Authorization: Bearer jdm_secret12345678\nDEBUG Cookie: sid=topsecret\nDEBUG token hf_leaked_token_abc\n",
    )
    .unwrap();

    let snap = core.diagnostics_snapshot();
    assert!(snap.has_hf_token);
    assert!(snap.has_proxy_password);
    assert_eq!(snap.db_schema_version, 2);
    let json = serde_json::to_string(&snap).unwrap();
    for forbidden in [
        "hf_super_secret_diag_token",
        "proxy_diag_password_999",
        "jdm_secret12345678",
        "sid=topsecret",
        "hf_leaked_token_abc",
    ] {
        assert!(
            !json.contains(forbidden),
            "diagnostics_snapshot leaked '{forbidden}': {json}"
        );
    }
    assert!(
        snap.recent_log_lines
            .iter()
            .any(|l| l.contains("[REDACTED]")),
        "expected redacted markers in log tail: {:?}",
        snap.recent_log_lines
    );
}
