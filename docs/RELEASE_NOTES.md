# Jenzo Download Manager (JDM & JTM) v1.0.1

Security hardening, Thin-LTO optimized release builds, CI verification gates, streamlined **English & Arabic (RTL)** localization, and fixed package-manager distribution for Windows, macOS, and Linux — built natively in **Rust + Tauri v2 + React 19** by **Jenzo**.

## What's New in v1.0.1

- **🔒 Security & Privacy Hardening:**
  - **Symlink-Safe Local API (`saveDir`):** Canonicalized path verification with symlink-component rejection in `/api/v1/downloads` and Metalink import.
  - **SSRF Protection on Automated Entry Points:** Local API, MCP (`jdm mcp`), and RSS/Atom polling block cloud metadata (`169.254.169.254`), loopback, and private RFC1918 ranges by default (opt-in `localApi.allowPrivateNetwork`; manual GUI LAN/NAS downloads remain unaffected).
  - **Encrypted Portable Vault (macOS & Linux):** Authenticated `JDMV1` encryption (BLAKE3 Encrypt-then-MAC) with OS-keyring master key + `0o600` permissions (Windows continues using Windows DPAPI).
  - **Clipboard & Keychain Privacy:** Clipboard monitor never reads the clipboard while disabled and keeps only a `SHA-256` digest in memory; macOS `security -i` arguments are strictly escaped; sensitive header list expanded (`X-Access-Token`, `Api-Key`, `X-Session-Token`).
- **⚡ Engine Resilience & Thin-LTO Release Builds:**
  - All CI release artifacts are now compiled with `[profile.dist]` optimizations (`opt-level = 3`, `lto = "thin"`, `codegen-units = 1`), and Windows Portable bundles `jdm.exe` alongside `jenzo.exe`.
  - Migrated `jenzo-engine` locks to `parking_lot` (no lock poisoning), hardened `jenzo-video` sidecar pipes, and restricted `jenzo.db` quarantine strictly to real SQLite corruption errors.
- **🌍 Focused English & Arabic (RTL) UI:** Removed incomplete third-party locales so JDM ships exclusively with 100%-complete **English** and **Arabic (RTL)**.
- **📦 Package Managers & CI Gates:** Fixed Winget & Homebrew Cask release URLs, added Arch Linux AUR `PKGBUILD` + `scripts/update-packaging.mjs`, and gated releases behind full automated tests, strict Clippy, and `cargo-deny`.

## Verify Checksums (`SHA256SUMS.txt`)

```powershell
# Windows (PowerShell)
Get-FileHash .\Jenzo.Download.Manager_1.0.1_x64-setup.exe -Algorithm SHA256
```

```bash
# macOS / Linux
shasum -a 256 -c SHA256SUMS.txt --ignore-missing
```

> **Note on Unsigned Open-Source Builds (SmartScreen & Gatekeeper):**
> Every binary in this release is built directly from source by GitHub Actions and covered by `SHA256SUMS.txt`. Because this project does not pay for a commercial EV Authenticode or Apple Developer ID certificate:
> - **Windows:** If SmartScreen prompts on first run, verify the SHA-256 digest above and click **More info → Run anyway**.
> - **macOS:** Builds are ad-hoc signed. Right-click the app → **Open**, or run `xattr -dr com.apple.quarantine "/Applications/Jenzo Download Manager.app"`.

See [CHANGELOG.md](https://github.com/Jenzo0/jenzo-download-manager/blob/main/CHANGELOG.md) for full details.
