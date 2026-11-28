# Jenzo Download Manager (JDM & JTM) v1.0.2

Deep engine-layer SSRF & DNS-rebinding defense, CycloneDX SBOM supply-chain attestation, SHA-pinned CI/Release pipelines, self-hosted Arabic variable typography, expanded integration tests, and privacy cleanup — built natively in **Rust + Tauri v2 + React 19** by **Jenzo**.

## What's New in v1.0.2

- **🔒 Engine-Layer SSRF & DNS-Rebinding Protection (`jenzo-engine`, `jenzo-core`):**
  - Added `SsrfPolicy` and a connect-time `SsrfGuardResolver` (`reqwest::dns::Resolve`) that validates resolved IP addresses on every initial request, redirect hop, mirror, HLS/DASH manifest, AES-128 key URI, Ollama model registry fetch, Local API call, MCP call, and RSS/Atom feed poll (closing DNS-rebinding TOCTOU gaps while keeping manual GUI LAN/NAS downloads working).
  - Separated RSS private-network opt-in into a dedicated `automation.allowPrivateRss` setting (default `false`).
  - Portable macOS/Linux vaults now immediately migrate legacy plaintext entries into authenticated `JDMV1` encryption on first startup, and SQLite corruption quarantine preserves `-wal`/`-shm` companion files for forensic recovery.
- **📦 Supply Chain, SBOM & CI Hardening:**
  - Every release now publishes a **CycloneDX SBOM (`jenzo-sbom.cdx.json`)** covered by `SHA256SUMS.txt`.
  - Pinned all GitHub Actions workflows to 40-character commit SHAs, added `.github/dependabot.yml`, added `cargo-llvm-cov` coverage gates in CI, and hardened `release.yml` to block partial releases if any OS target fails.
- **🎨 Self-Hosted Arabic Typography & Leaner Production Bundle:**
  - Bundled **Noto Sans Arabic Variable** (SIL OFL 1.1) locally for crisp offline Arabic RTL rendering alongside Inter and JetBrains Mono.
  - Excluded `mock.ts` from production Tauri bundles (`import.meta.env.DEV`) and removed the legacy donation QR image completely from the app and Git history.
- **🧪 Expanded Integration Coverage:** Added end-to-end integration tests for engine SSRF/redirect blocking, `jdm mcp` JSON-RPC stdio, `jenzo-torrent` session initialization, Ollama SSRF rejection, and Arabic localization completeness.

## Verify Checksums (`SHA256SUMS.txt`) & SBOM

```powershell
# Windows (PowerShell)
Get-FileHash .\Jenzo.Download.Manager_1.0.2_x64-setup.exe -Algorithm SHA256
```

```bash
# macOS / Linux
shasum -a 256 -c SHA256SUMS.txt --ignore-missing
```

The full machine-readable dependency inventory for this release is attached as **`jenzo-sbom.cdx.json`** (CycloneDX JSON).

> **Note on Unsigned Open-Source Builds (SmartScreen & Gatekeeper):**
> Every binary in this release is built directly from source by GitHub Actions and covered by `SHA256SUMS.txt`. Because this project does not pay for a commercial EV Authenticode or Apple Developer ID certificate:
> - **Windows:** If SmartScreen prompts on first run, verify the SHA-256 digest above and click **More info → Run anyway**.
> - **macOS:** Builds are ad-hoc signed. Right-click the app → **Open**, or run `xattr -dr com.apple.quarantine "/Applications/Jenzo Download Manager.app"`.

See [CHANGELOG.md](https://github.com/Jenzo0/jenzo-download-manager/blob/main/CHANGELOG.md) for full details.
