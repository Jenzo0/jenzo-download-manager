# Security Architecture & Threat Model

## Assets & Trust Boundaries

| Asset | Storage Location (v1.7+) | Protection Mechanism |
| :--- | :--- | :--- |
| `hugging_face.token`, `proxy.password` | `SecretStore` (OS Credential Manager / Keychain / Secret Service; Portable: Windows DPAPI `vault.dpapi` with protected DACL) | Never written plaintext to `jenzo.db`, never exported by `export_settings()`, masked as `••••••••` in WebView IPC, redacted in `Debug`. |
| In-flight HTTP auth, cookies, sensitive headers, grabber logins | `SecretStore` (Installed: OS store; Portable: RAM-only session) | Stripped before SQLite write, hydrated only inside `jobs.rs` / `grab.rs`, deleted immediately upon completion or deletion. |
| Loopback IPC token (`ipc.json`) | `<data_dir>/ipc.json` | 256-bit OS `getrandom` hex token, atomic random temp creation (`0o600` Unix, protected current-user Windows DACL), symlink-checked by `jenzo-native-host`. |
| SQLite database (`jenzo.db*`) & backups | `<data_dir>/` & `<data_dir>/backups/` | Owner-only directory/file permissions (`0o700`/`0o600` Unix, protected Windows DACL), zero plaintext secrets. |
| Downloaded files & extracted archives | User download/category folders | `filename::sanitize` (device names, traversal, control chars), pure-Rust `archive::extract_safe` (Zip Slip, symlink, ratio & size caps), optional antivirus hook. |

## STRIDE Threat Summary & Mitigations

| Threat | Vector | Mitigation (Verified) |
| :--- | :--- | :--- |
| **Credential Disclosure (I)** | Local user or backup tool reads `jenzo.db` or exported settings JSON | `SecretStore` vault + `redacted_for_storage()` + `extract_request_secrets()` + startup migration (`tests/security.rs`). |
| **Session Hijacking (I/S)** | Download origin redirects to third-party CDN or untrusted host | `fetcher.rs` strips `Cookie`, `Authorization`, `Proxy-Authorization`, `X-Api-Key`, `X-Auth-Token` and suppresses `AuthState` when `!is_own_site(url)` (`tests/http.rs`). |
| **Disk Exhaustion / Arbitrary Write (T/D)** | Malicious `.zip`/`.tar*` archive (ZIP bomb, `../../` Zip Slip, symlink escape) | Pure-Rust `archive.rs` enforces entry count (10k), single-file (10 GiB), total (25 GiB / 80% free disk), ratio (100:1 > 10 MiB), depth (64), symlink rejection, and zero external `tar` execution (`archive::tests`). |
| **Arbitrary Command Execution (E)** | Malicious imported settings JSON setting `antivirus.command` / `ytdlpPath` / `ffmpegPath` | `Settings::sanitize_imported()` strips all executable paths and disables custom antivirus on import (`tests/security.rs`). |
| **Local IPC Hijacking / DNS Rebinding (S/E)** | Malicious web page probes `127.0.0.1:<port>` or reads `ipc.json` via symlink | `Origin` header rejected (`403`), non-loopback `Host` rejected (`403`), 4 MiB body limit, auth-failure rate limit (`429`), constant-time token compare, symlink check in `jenzo-native-host`, owner-only ACL (`ipc::tests`). |
| **WebView Privilege Escalation (E)** | Secondary window invokes privileged Tauri plugin or arbitrary filesystem command | Per-window capabilities (`default.json`, `dialogs.json`, `overlay.json`), tightened CSP (no `http:` images, `object-src 'none'`), path-scoped `open_file`/`reveal_path`/`open_path`/`extract_archive`, `.torrent` + 32 MiB cap on `read_torrent_file`. |
| **Local API / MCP Abuse (I/E)** | AI agent or external script attempts to read cookies/tokens, write outside download folders, or call admin endpoints | Opt-in localhost-only (`127.0.0.1`), SHA-256-hashed scoped Bearer tokens (`read`/`downloads:write`/`models`/`admin`), anti-CSRF `Origin`/`Host` 403 checks, 429 rate limiting, managed-directory write validation, sanitized `PublicDownloadItem` DTOs, and MCP allowlist of 8 safe tools excluding credentials/settings/shell (`api::tests`, `mcp::tests`). |
| **Webhook SSRF & Malicious Feeds (T/I)** | Imported settings or automation webhook targets cloud metadata (`169.254.169.254`) or localhost services | `validate_webhook_url` + DNS-resolution IP re-verification blocks non-HTTPS, loopback, RFC1918, CGNAT, ULA, and link-local targets by default; `Settings::sanitize_imported()` strips imported Local API tokens and webhooks (`automation::tests`, `tests/security.rs`). |
