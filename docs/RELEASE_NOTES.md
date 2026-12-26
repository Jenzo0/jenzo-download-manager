# Jenzo Download Manager (JDM & JTM) v1.1.0

## What's New in v1.1.0

- Retry failed SQLite saves, serialize download starts and disregard stale job results. Rebuild the window state after missed events.
- Report failed scans and installer launch errors. Limit antivirus concurrency and runtime. Keep detected files under a random quarantine name when the filesystem permits.
- Verify HTTP replacement links against saved transfer metadata. Check completed files for missing entries, size mismatches and SHA-256 duplicates.
- Add model memory hints, opt-in queue prioritization, monthly payload alerts, interface limits and low-resource mode. Use the existing search field for commands.
- Add optional Node tools for encrypted exports, scoped workflows, one-device HTTPS pairing and QR image input.

## Verify Checksums (`SHA256SUMS.txt`), SBOMs & Provenance

```powershell
# Windows (PowerShell)
Get-FileHash .\Jenzo.Download.Manager_1.1.0_x64-setup.exe -Algorithm SHA256
```

```bash
# macOS / Linux
shasum -a 256 -c SHA256SUMS.txt --ignore-missing
```

```bash
# Verify GitHub SLSA build provenance attestation
gh attestation verify .\Jenzo.Download.Manager_1.1.0_x64-setup.exe -R Jenzo0/jenzo-download-manager
```

Machine-readable dependency inventories are attached as **`jenzo-sbom.cdx.json`** and per-platform **`jenzo-sbom-<platform>.cdx.json`** (CycloneDX JSON).

> **Note on Unsigned Open-Source Builds (SmartScreen & Gatekeeper):**
> Every binary in this release is built directly from source by GitHub Actions and covered by `SHA256SUMS.txt` and SLSA build provenance. Because this project does not pay for a commercial EV Authenticode or Apple Developer ID certificate:
> - **Windows:** If SmartScreen prompts on first run, verify the SHA-256 digest above and click **More info → Run anyway**.
> - **macOS:** Builds are ad-hoc signed. Right-click the app → **Open**, or run `xattr -dr com.apple.quarantine "/Applications/Jenzo Download Manager.app"`.

See [CHANGELOG.md](https://github.com/Jenzo0/jenzo-download-manager/blob/main/CHANGELOG.md) for full details.
