# Security Policy — Jenzo Download Manager (JDM & JTM)

## Supported Versions

Security fixes are released as new immutable patch versions (`v1.x.y`). Published release binaries are never silently overwritten under an existing version tag.

| Version | Supported |
| :--- | :---: |
| `1.0.x` | ✅ Active |

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report security issues privately using **GitHub Private Vulnerability Reporting**:
- Open the repository's **Security** tab at `https://github.com/Jenzo0/jenzo-download-manager/security/advisories/new`
- Include:
  1. Affected version, OS, and installation mode (Installer vs. Portable).
  2. Exact reproduction steps or proof-of-concept.
  3. Impact assessment (credential disclosure, local privilege escalation, archive traversal, etc.).

We aim to acknowledge reports within 72 hours and coordinate a fix and advisory before public disclosure.

## Security Architecture Highlights

- **Credential Isolation:** Long-lived tokens (`hugging_face.token`, `proxy.password`) and in-flight download/grabber credentials are never stored in plaintext inside `jenzo.db` or exported by `export_settings()`. Installed builds use the OS credential store (Windows Credential Manager, macOS Keychain with sanitized interactive arguments, Linux Secret Service). Portable builds encrypt persisted settings via Windows DPAPI (`CryptProtectData`) on Windows, and via authenticated `JDMV1` (BLAKE3 keyed stream + Encrypt-then-MAC) on macOS/Linux using a 256-bit OS-keyring master key (automatically migrating any legacy plaintext vault on first read; headless systems fall back to a machine-scoped key with an explicit diagnostic warning and `0o600` owner-only permissions), while keeping per-download session credentials strictly in RAM.
- **Engine-Layer SSRF, DNS-Rebinding & Path-Traversal Defenses:** Automated/remote entry points — Local API (`/api/v1/*`), MCP (`jdm mcp`), RSS/Atom feed polling (`automation.allowPrivateRss`, default `false`), Ollama/AI model registry lookups, HLS/DASH playlists and AES-128 key URIs, Metalink imports, and post-download webhooks — enforce `SsrfPolicy` inside `jenzo-engine` with a custom `SsrfGuardResolver` that validates resolved IP addresses at TCP connect time (closing DNS-rebinding TOCTOU windows) and re-validates every HTTP redirect hop. Cloud metadata endpoints (`169.254.169.254`, `169.254.170.2`, `fd00:ec2::254`, `metadata.google.internal`), loopback, link-local, CGNAT, and RFC1918 private IPs are blocked by default (with explicit opt-in toggles `localApi.allowPrivateNetwork` / `automation.allowPrivateWebhooks` / `automation.allowPrivateRss`), while manual desktop GUI downloads retain full LAN/NAS support. API `saveDir` targets are canonicalized and reject any symbolic-link component outside managed folders.
- **Cross-Origin Redirect Protection:** Sensitive headers (`Authorization`, `Proxy-Authorization`, `Cookie`, `X-Api-Key`, `Api-Key`, `X-Auth-Token`, `X-Access-Token`, `X-Session-Token`) and HTTP auth handshakes are stripped whenever a download redirects off its original origin, and redirects to non-`http`/`https` schemes are blocked.
- **Clipboard Privacy:** The optional clipboard monitor skips reading the OS clipboard completely while disabled, honors Windows/macOS password-manager concealment flags, and retains only a `SHA-256` digest in memory rather than raw clipboard text.
- **Pure-Rust Safe Archive Extraction:** `.zip`, `.tar`, `.tar.gz`, `.tgz`, `.tar.xz`, and `.txz` extraction runs in pure Rust with strict path-traversal (Zip Slip), symlink/hardlink, entry-count, file-size, total-size, and compression-ratio limits.
- **Hardened Local IPC:** Loopback-only (`127.0.0.1`), 256-bit OS-random Bearer token with constant-time comparison, owner-only file permissions (`0o600` atomic creation on Unix, protected current-user Windows DACL), symlink rejection in `jenzo-native-host`, `Origin`/`Host` validation against CSRF and DNS rebinding, 4 MiB body cap, and auth-failure rate limiting.
- **Least-Privilege Tauri Shell:** Per-window capability policies (`main`, `dialogs`, `overlay`), strict CSP, path-scoped filesystem commands, and executable-path sanitization on `import_settings()`.
- **Verified External Tools & Supply Chain:** Managed `yt-dlp`, `ffmpeg`, and `deno` binaries are downloaded on demand as isolated external processes (never linked into the MIT binary) and `SHA-256` verified against upstream checksum manifests before activation. Every GitHub Release ships a CycloneDX SBOM (`jenzo-sbom.cdx.json`) alongside `SHA256SUMS.txt`, and all CI/Release GitHub Actions are pinned to 40-character commit SHAs.
