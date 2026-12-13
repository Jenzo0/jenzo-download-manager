# Release & Rollback Strategy (`v1.0.2+`)

## Release Policy
- Every release is tagged cleanly as an immutable semantic version (`v1.0.0`, `v1.0.1`, `v1.0.2`, ...).
- Published release assets in GitHub Releases are never silently overwritten; `.github/workflows/release.yml` checks `isDraft == false` and aborts if an asset with the same filename already exists on a published tag.
- If a regression is found after publication, bump the patch version (`v1.0.2` → `v1.0.3`) and publish a new release with updated `SHA256SUMS.txt` and `latest.json`.

## Verification Gates Before Tagging
1. `python -m unittest scripts/test_make_latest_json.py`
2. `cargo fmt --all -- --check`
3. `cargo clippy --workspace --all-targets -- -D warnings`
4. `cargo test --workspace` (after building `app`, `extension`, and the debug sidecar)
5. `npm run typecheck && npm test && npm run build && npm audit --omit=dev --audit-level=high` in both `app/` and `extension/`
6. Smoke test desktop executable (`jenzo.exe`), native host (`jenzo-native-host.exe`), and CLI/MCP (`jdm.exe --version`, `jdm.exe mcp`).

## In-App Auto-Updater Signing (`TAURI_SIGNING_PRIVATE_KEY`)

The Tauri v2 updater (`app/src-tauri/tauri.conf.json`) verifies every downloaded update bundle against the embedded Minisign public key ID **`66EE497E882D74CB`** (`plugins.updater.pubkey`) using the manifest at:
`https://github.com/Jenzo0/jenzo-download-manager/releases/latest/download/latest.json`.

### Configuring GitHub Repository Secrets
1. Locate the private signing key matching public key ID `66EE497E882D74CB` (or generate a new keypair with `npx tauri signer generate -w ~/.tauri/jenzo.key` and update `plugins.updater.pubkey` in `app/src-tauri/tauri.conf.json` if rotating keys).
2. In GitHub → **Settings → Secrets and variables → Actions → Repository secrets**, configure:
   - `TAURI_SIGNING_PRIVATE_KEY`: full contents of the Minisign private key file (or base64-encoded key string expected by `tauri-cli`).
   - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: the passphrase protecting `TAURI_SIGNING_PRIVATE_KEY` (leave empty/unset only if the key has no passphrase).
3. Verify the next release tag (`v*`):
   - `build` runs `tauri build --config '{"bundle":{"createUpdaterArtifacts":true}}'` across `windows-x64`, `linux-x64`, `macos-arm64`, and `macos-x64`, producing `.sig` files alongside each update bundle.
   - `publish` normalizes bundle and `.sig` filenames (`tr " " "."`), runs `scripts/make-latest-json.py` with `--require-platforms` and `--out-dir out`, and validates that every `url` in `out/latest.json` is space-free and matches an asset in `out/`.
   - Any missing platform, missing `.sig`, version mismatch, or missing `out/` asset fails the `publish` job instead of silently shipping without `latest.json`.

### Unsigned Fallback Behavior
When `TAURI_SIGNING_PRIVATE_KEY` is **not** set, `.sig` files and `latest.json` are not generated. In that case:
- `app/src-tauri/src/updates.rs` catches the missing/failing `latest.json` check and queries `https://api.github.com/repos/Jenzo0/jenzo-download-manager/releases/latest` (skipping drafts and prereleases, comparing SemVer against `CARGO_PKG_VERSION`).
- `UpdateBanner.tsx` receives `canInstall: false` and points the **"Get the update"** button directly to `https://github.com/Jenzo0/jenzo-download-manager/releases/tag/v<version>` so users can download installers and verify `SHA256SUMS.txt` manually.

## Upgrade Verification Checklist (Preserving Queue & Settings)

Before or immediately after shipping a release, verify an upgrade from the previous version (`N-1` → `N`) preserves existing downloads, queues, schedules, settings, and saved credentials across every distribution format:

1. **Pre-upgrade baseline (on `N-1`):**
   - Create a custom queue and add at least one queued/paused download item plus one completed item.
   - Change a non-default setting (e.g., language, theme, speed limit, or default directory) and save a credential/token (proxy password or Hugging Face token).
   - Confirm browser extension connection in **Settings → Browser integration**.
2. **Windows NSIS (`*_x64-setup.exe`, `canInstall: true` when signed):**
   - Data directory: `%APPDATA%\Jenzo\jenzo.db` (plus `backups/` and Windows Credential Manager).
   - Upgrade via the in-app **"Restart & update"** banner (when `latest.json` is signed) or by running the new NSIS installer over `N-1`.
   - Verify the app restarts cleanly, `jenzo.db` opens with no corruption warnings, all queues/items/settings/credentials remain intact, and `jenzo-native-host.exe` reconnects to the browser extension.
3. **Windows Portable (`Jenzo-<version>-windows-x64-portable.zip`, always `canInstall: false`):**
   - Data directory: `<exe dir>\data\jenzo.db` and DPAPI-encrypted `<exe dir>\data\vault.dpapi` (activated by `portable.txt` next to `jenzo.exe`).
   - Extract the new portable archive over the existing portable directory (or replace `jenzo.exe`, `jdm.exe`, `jenzo-native-host.exe`, `extension/`, and runtime DLLs while keeping `portable.txt` and `data/` intact).
   - Verify **Get the update** opens the GitHub release tag page, and after manual replacement all queue items, settings, and `vault.dpapi` secrets remain intact without writing to `%APPDATA%\Jenzo`.
4. **macOS (`Jenzo_<version>_aarch64.dmg` / `Jenzo_<version>_x64.dmg` & `Jenzo_<version>_*.app.tar.gz`):**
   - Data directory: `~/Library/Application Support/Jenzo/jenzo.db` (and Keychain / `JDMV1` vault when portable).
   - Upgrade via the in-app updater (`.app.tar.gz` when signed) or by replacing the `.app` bundle from the `.dmg`.
   - Verify queues, downloads, settings, and native messaging registration persist after restart.
5. **Linux (`*_amd64.AppImage`, `*_amd64.deb`, `*.rpm`):**
   - Data directory: `$XDG_DATA_HOME/jenzo/jenzo.db` (default `~/.local/share/jenzo/jenzo.db`).
   - Upgrade the AppImage (in-app when signed and `APPIMAGE` is set, or by replacing the executable) or upgrade via `apt` / `dnf`.
   - Verify queues, downloads, settings, and `dev.jenzo.host` browser integration persist after restart.

## Recovery & Rollback
- **Database resilience:** `jenzo.db` runs `PRAGMA quick_check(1)` at startup, quarantines corrupt files (preserving `-wal`/`-shm` companions), and automatically restores from the latest verified `VACUUM INTO` snapshot in `<data_dir>/backups/`.
- **Portable isolation:** Portable builds keep all state in `./data/` alongside `jenzo.exe` and encrypt saved secrets with Windows DPAPI (`vault.dpapi`).
- **Release rollback:** Never delete or overwrite a broken published tag's assets in place; ship a new patch tag (`vX.Y.(Z+1)`) reverting the offending change so `latest.json`, `SHA256SUMS.txt`, and package-manager manifests advance monotonically.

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
