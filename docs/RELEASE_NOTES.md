# Jenzo Download Manager (JDM & JTM) v1.0.3

Audit remediation release hardening dependency supply-chain compliance, multi-platform auto-updater manifests and fallback discovery, Windows browser E2E CI/release gates, per-platform CycloneDX SBOMs with SLSA build provenance, and explicit privacy documentation and invariant tests — built natively in **Rust + Tauri v2 + React 19** by **Jenzo**.

## What's New in v1.0.3

- **🔒 Rust Dependency & `cargo-deny` Remediation:**
  - Updated `serde_json` (`1.0.154` → `1.0.157`, resolving `RUSTSEC-2026-0649` and `RUSTSEC-2026-0650`) and replaced yanked `pin-project-lite` (`0.2.17` → `0.2.19`) and `serde`/`serde_core`/`serde_derive` (`1.0.229` → `1.0.230`) so `cargo-deny check --all-features` passes cleanly across all platforms without unrelated RustCrypto churn.
- **🔄 Multi-Platform Auto-Updater Feed & GitHub Releases Fallback:**
  - Fixed `scripts/make-latest-json.py` and `.github/workflows/release.yml` so `latest.json` discovers normalized bundle filenames across Windows, macOS (ARM64 + Intel), and Linux, normalizes `.sig` artifacts, parses `## What's New` headings case-insensitively, validates asset URLs against `out/`, and fails release publishing on missing signed platform bundles instead of silently dropping `latest.json`.
  - Added an in-app GitHub Releases API fallback in `updates.rs` + `UpdateBanner.tsx` so installations on unsigned builds or package-manager/portable formats cleanly receive update notifications linking directly to `releases/tag/v<version>`.
- **🧪 Automated Browser E2E CI & Release Gate:**
  - Added step `(0)` to `extension/e2e/run.mjs` verifying real `jenzo-native-host` auto-launch on first capture without duplicate browser downloads, separated real-app smoke checks into `extension/e2e/smoke-real-app.mjs`, and gated both `ci.yml` (`extension-e2e`) and `release.yml` (`verify-extension-e2e`) on Windows Chromium + native-host E2E.
- **📦 Per-Platform SBOMs, SLSA Provenance & Privacy Matrix:**
  - Added per-OS CycloneDX SBOM artifacts (`jenzo-sbom-<platform>.cdx.json`) alongside the repo-wide `jenzo-sbom.cdx.json` and signed SLSA build provenance attestations (`actions/attest-build-provenance`) covering all release assets and `SHA256SUMS.txt`.
  - Documented `deny.toml` advisory review cadence, external media tools (`yt-dlp`, `ffmpeg`, `deno`) lifecycle separation, and added `PRIVACY.md` (local-only inventory, outbound network matrix, `<all_urls>` rationale, and clean-profile check) backed by Rust `Settings::default()` and extension manifest/bundle privacy tests.

## Verify Checksums (`SHA256SUMS.txt`), SBOMs & Provenance

```powershell
# Windows (PowerShell)
Get-FileHash .\Jenzo.Download.Manager_1.0.3_x64-setup.exe -Algorithm SHA256
```

```bash
# macOS / Linux
shasum -a 256 -c SHA256SUMS.txt --ignore-missing
```

```bash
# Verify GitHub SLSA build provenance attestation
gh attestation verify .\Jenzo.Download.Manager_1.0.3_x64-setup.exe -R Jenzo0/jenzo-download-manager
```

Machine-readable dependency inventories are attached as **`jenzo-sbom.cdx.json`** and per-platform **`jenzo-sbom-<platform>.cdx.json`** (CycloneDX JSON).

> **Note on Unsigned Open-Source Builds (SmartScreen & Gatekeeper):**
> Every binary in this release is built directly from source by GitHub Actions and covered by `SHA256SUMS.txt` and SLSA build provenance. Because this project does not pay for a commercial EV Authenticode or Apple Developer ID certificate:
> - **Windows:** If SmartScreen prompts on first run, verify the SHA-256 digest above and click **More info → Run anyway**.
> - **macOS:** Builds are ad-hoc signed. Right-click the app → **Open**, or run `xattr -dr com.apple.quarantine "/Applications/Jenzo Download Manager.app"`.

See [CHANGELOG.md](https://github.com/Jenzo0/jenzo-download-manager/blob/main/CHANGELOG.md) for full details.
