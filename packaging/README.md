# Jenzo Download Manager — Packaging & Distribution Guide

This directory contains native packaging assets and store/package-manager manifest templates for **Jenzo Download Manager (`JDM` & `JTM`)**.

## Directory Layout

| Path | Target | Notes |
| :--- | :--- | :--- |
| `packaging/windows/` | Windows NSIS/MSI hooks + Portable README | Used by Tauri bundler and `scripts/make-portable.ps1` |
| `packaging/winget/` | Windows Package Manager (`winget`) | Multi-file manifest templates for `Jenzo.JenzoDownloadManager` |
| `packaging/scoop/` | Scoop portable package (`jenzo.json`) | Exposes both `jenzo` GUI and `jdm` CLI, persists `data/` |
| `packaging/homebrew/` | macOS Homebrew Cask | Universal / arch-specific `.dmg` cask template |
| `packaging/linux/` | Linux `.desktop`, `postinst.sh`, `prerm.sh` | Registers `dev.jenzo.host` native messaging host for system packages |

## Release Checksum Substitution

Before submitting manifests to `microsoft/winget-pkgs`, a Scoop bucket, or `homebrew-cask`:

1. Publish the GitHub Release via `.github/workflows/release.yml` (verified SHA-256 sums emitted alongside artifacts).
2. Replace every `REPLACE_WITH_*_SHA256_ON_PUBLISH` placeholder with the exact uppercase SHA-256 digest of the published release asset.
3. Validate locally:
   - **Winget:** `winget validate --manifest source/packaging/winget`
   - **Scoop:** `scoop install source/packaging/scoop/jenzo.json`
   - **Homebrew:** `brew audit --cask --strict source/packaging/homebrew/jenzo-download-manager.rb`

## Windows Portable Package

`source/scripts/make-portable.ps1` bundles:
- `jenzo.exe` (desktop GUI)
- `jenzo-native-host.exe` (browser native messaging bridge)
- `jdm.exe` (official CLI & safe opt-in MCP server, when built)
- `WebView2Loader.dll` (when present)
- `portable.txt` (enables `./data/` storage + Windows DPAPI credential vault `vault.dpapi`)
- `extension/chromium` & `extension/firefox` unpacked MV3 builds
