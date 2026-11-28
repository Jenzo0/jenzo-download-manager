# Jenzo Download Manager — Packaging & Distribution Guide

This directory contains native packaging assets and store/package-manager manifest templates for **Jenzo Download Manager (`JDM` & `JTM`)**.

## Directory Layout

| Path | Target | Notes |
| :--- | :--- | :--- |
| `packaging/windows/` | Windows NSIS/MSI hooks + Portable README | Used by Tauri bundler and `scripts/make-portable.ps1` |
| `packaging/winget/` | Windows Package Manager (`winget`) | Multi-file manifest templates for `Jenzo.JenzoDownloadManager` |
| `packaging/scoop/` | Scoop portable package (`jenzo.json`) | Exposes both `jenzo` GUI and `jdm` CLI, persists `data/` |
| `packaging/homebrew/` | macOS Homebrew Cask | Apple Silicon & Intel `.dmg` cask template |
| `packaging/aur/` | Arch Linux AUR (`PKGBUILD`) | Binary package (`jenzo-download-manager-bin`) from published `.deb` |
| `packaging/linux/` | Linux `.desktop`, `postinst.sh`, `prerm.sh` | Registers `dev.jenzo.host` native messaging host for system packages |

## Release Checksum Substitution

Before submitting manifests to `microsoft/winget-pkgs`, a Scoop bucket, `homebrew-cask`, or the Arch AUR:

1. Publish the GitHub Release via `.github/workflows/release.yml` (verified `SHA256SUMS.txt` is uploaded automatically).
2. Run the automated sync script to populate exact versions and SHA-256 digests across every manifest:
   ```bash
   node scripts/update-packaging.mjs --tag v1.0.1
   ```
3. Validate locally:
   - **Winget:** `winget validate --manifest packaging/winget`
   - **Scoop:** `scoop install packaging/scoop/jenzo.json`
   - **Homebrew:** `brew audit --cask --strict packaging/homebrew/jenzo-download-manager.rb`
   - **AUR:** `makepkg --printsrcinfo > packaging/aur/.SRCINFO`

## Windows Portable Package

`source/scripts/make-portable.ps1` bundles:
- `jenzo.exe` (desktop GUI)
- `jenzo-native-host.exe` (browser native messaging bridge)
- `jdm.exe` (official CLI & safe opt-in MCP server, when built)
- `WebView2Loader.dll` (when present)
- `portable.txt` (enables `./data/` storage + Windows DPAPI credential vault `vault.dpapi`)
- `extension/chromium` & `extension/firefox` unpacked MV3 builds
