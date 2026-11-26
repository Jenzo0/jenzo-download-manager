# Security Policy — Jenzo Download Manager (JDM & JTM)

## Supported Versions

Security fixes are released as new immutable patch versions (`v1.x.y`). Published release binaries are never silently overwritten under an existing version tag.

| Version | Supported |
| :--- | :---: |
| `1.7.x` (Security Hardening) | ✅ Active |
| `1.6.x` | ⚠️ Upgrade to `1.7.x` |
| `< 1.6.0` | ❌ Unsupported |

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

- **Credential Isolation:** Long-lived tokens (`hugging_face.token`, `proxy.password`) and in-flight download/grabber credentials are never stored in plaintext inside `jenzo.db` or exported by `export_settings()`. Installed builds use the OS credential store (Windows Credential Manager, macOS Keychain, Linux Secret Service); Portable builds protect settings via Windows DPAPI (`CryptProtectData`) and keep download session credentials in RAM only.
- **Cross-Origin Redirect Protection:** Sensitive headers (`Authorization`, `Proxy-Authorization`, `Cookie`, `X-Api-Key`, `X-Auth-Token`) and HTTP auth handshakes are stripped whenever a download redirects off its original origin, and redirects to non-`http`/`https` schemes are blocked.
- **Pure-Rust Safe Archive Extraction:** `.zip`, `.tar`, `.tar.gz`, `.tgz`, `.tar.xz`, and `.txz` extraction runs in pure Rust with strict path-traversal (Zip Slip), symlink/hardlink, entry-count, file-size, total-size, and compression-ratio limits.
- **Hardened Local IPC:** Loopback-only (`127.0.0.1`), 256-bit OS-random Bearer token with constant-time comparison, owner-only file permissions (`0o600` atomic creation on Unix, protected current-user Windows DACL), symlink rejection in `jenzo-native-host`, `Origin`/`Host` validation against CSRF and DNS rebinding, 4 MiB body cap, and auth-failure rate limiting.
- **Least-Privilege Tauri Shell:** Per-window capability policies (`main`, `dialogs`, `overlay`), strict CSP, path-scoped filesystem commands, and executable-path sanitization on `import_settings()`.
- **Verified External Tools:** Managed `yt-dlp`, `ffmpeg`, and `deno` binaries are SHA-256 verified against upstream checksum manifests before activation.
