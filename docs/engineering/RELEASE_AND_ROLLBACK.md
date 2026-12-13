# Release & Rollback Strategy (`v1.0.0`)

## Release Policy
- Every release is tagged cleanly as an immutable semantic version (`v1.0.0`, `v1.0.1`, ...).
- Published release assets in GitHub Releases are never silently overwritten; `.github/workflows/release.yml` enforces an immutability guard (`ALLOW_OVERWRITE=true` required for intentional rebuilds of unpublished drafts).
- If a regression is found after publication, bump the patch version (`v1.0.0` → `v1.0.1`) and publish a new release with updated `SHA256SUMS.txt`.

## Verification Gates Before Tagging
1. `cargo fmt --all -- --check`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `cargo test --workspace --exclude jenzo-app`
4. `npm run typecheck && npm test && npm run build && npm audit --omit=dev --audit-level=high` in both `source/app` and `source/extension`
5. Smoke test desktop executable (`jenzo.exe`), native host (`jenzo-native-host.exe`), and CLI/MCP (`jdm.exe --version`, `jdm.exe mcp`).

## Recovery & Rollback
- **Database resilience:** `jenzo.db` runs `PRAGMA quick_check(1)` at startup, quarantines corrupt files, and automatically restores from the latest verified `VACUUM INTO` snapshot in `<data_dir>/backups/`.
- **Portable isolation:** Portable builds keep all state in `./data/` alongside `jenzo.exe` and encrypt saved secrets with Windows DPAPI (`vault.dpapi`).

## Supply-Chain SBOMs & SLSA Build Provenance
- **Per-platform & repo-wide SBOMs:** `.github/workflows/release.yml` runs `anchore/sbom-action` both inside each OS build runner (producing `jenzo-sbom-windows-x64.cdx.json`, `jenzo-sbom-linux-x64.cdx.json`, `jenzo-sbom-macos-arm64.cdx.json`, and `jenzo-sbom-macos-x64.cdx.json`) and in the `publish` job (producing `jenzo-sbom.cdx.json`). All SBOMs are attached to the GitHub Release and covered by `SHA256SUMS.txt`.
- **SLSA build provenance:** The `publish` job requests OIDC `id-token: write` and `attestations: write` permissions to generate signed build provenance via `actions/attest-build-provenance` across `out/*` and `sums/SHA256SUMS.txt`. Consumers can verify any downloaded release asset with:
  ```bash
  gh attestation verify <downloaded-asset> -R Jenzo0/jenzo-download-manager
  ```
- **Dual `zip` versions in SBOMs:** `jenzo-sbom*.cdx.json` lists both `zip 4.6.1` (transitive via `tauri-plugin-updater 2.12.0`, used solely for Ed25519-signed updater archives) and `zip 9.8.2` (direct workspace dependency used by `jenzo-core` safe archive extraction and `jenzo-video` tool installation). See `deny.toml` and `docs/engineering/AUDIT_AND_DEFECTS.md`.

## External Media Tools (`yt-dlp`, `ffmpeg`/`ffprobe`, `deno`) Lifecycle & Separation
- **Explicit separation from core installer & SBOM:** `yt-dlp`, `ffmpeg`/`ffprobe`, and `deno` are **never** compiled into or linked with the MIT-licensed `jenzo` / `jdm` core binaries, and therefore do not appear inside `jenzo-sbom*.cdx.json` (Linux `.deb`/`.rpm` packaging declares system `ffmpeg` as an OS package dependency; desktop/portable installers ship none of the three binaries). They execute strictly as isolated child processes managed by `crates/jenzo-video/src/tools.rs`.
- **Resolution order:** User-configured custom path (`video.ytdlpPath` / `video.ffmpegPath`) → managed binary inside `<data_dir>/tools/` → system `PATH` → missing.
- **Download, SHA-256 verification, and update lifecycle:**
  1. **Trigger:** On startup when `video.autoUpdate` (`true` by default) is enabled (`ensure_tools` + `update_ytdlp`), manually via **Settings › Video & streams**, or on demand before video probing/downloading.
  2. **Tag & manifest resolution:** Resolves concrete release tags before fetching checksums so manifest and archive always match the exact same release:
     - `yt-dlp`: `yt-dlp/yt-dlp-nightly-builds` (default) or `yt-dlp/yt-dlp` (`SHA2-256SUMS`).
     - `deno`: `denoland/deno` (`<asset>.sha256sum`).
     - `ffmpeg` + `ffprobe`: `BtbN/FFmpeg-Builds` on Windows/Linux (`checksums.sha256`); `ffmpeg.martin-riedl.de` concrete redirect target on macOS (`<url>.sha256`).
  3. **Pre-activation SHA-256 verification:** Streams into a temporary `.part` file in `<data_dir>/tools/`, hashes on the fly, and aborts + deletes the temp file on any mismatch (`ChecksumMismatch`).
  4. **Safe extraction & atomic activation:** `extract_zip_tree` rejects path traversal (`enclosed_name`) and symlinks (`0o120000`). Unpacked `yt-dlp` builds unpack into `tools/yt-dlp-<tag>/` and atomically switch `tools/yt-dlp.json` (`atomic_replace` for single binaries).
- **Tool rollback:** Delete `<data_dir>/tools/` (or remove `yt-dlp.json`) and re-run *Install / repair tools*, or point `video.ytdlpPath` / `video.ffmpegPath` to a pinned system binary with `video.autoUpdate = false`.
