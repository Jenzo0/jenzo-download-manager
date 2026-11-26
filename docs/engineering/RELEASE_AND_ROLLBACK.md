# Release Checklist & Rollback Plan

## Pre-Release Verification Gate
1. All automated suites pass with zero failures and zero Clippy warnings (`cargo fmt --check`, `cargo test --workspace --exclude jenzo-app`, `cargo clippy --workspace --all-targets -- -D warnings`, `app` & `extension` typecheck + Vitest).
2. Security regression suite (`jenzo-core --test security`, `jenzo-engine --test http cross_origin_redirect_strips_cookies_and_auth`, `jenzo-core --lib ipc`, `archive`, `secrets`, `db`) verified green.
3. Version synchronized via `node source/scripts/bump-version.mjs <version>` across all manifests (`Cargo.toml`, `tauri.conf.json`, `app/package.json`, `extension/package.json`).
4. `CHANGELOG.md` and `docs/RELEASE_NOTES.md` updated.
5. Portable build tested locally on Windows (`.\build.bat portable` or MSVC equivalent) verifying existing `jenzo.db` opens without data loss and legacy plaintext secrets migrate automatically.

## Immutable Release Policy
- Published GitHub release binaries are **immutable**: `.github/workflows/release.yml` fails if a tag is already published (`isDraft == false`) and an asset with the same filename already exists.
- If a regression is found after publication, bump the patch version (`v1.7.0` → `v1.7.1`) and publish a new release.

## External Requirements (Requiring Maintainer Credentials / Paid Certificates)
- **Windows Authenticode Code Signing:** Requires an EV/OV code-signing certificate (e.g., Azure Trusted Signing or DigiCert/Sectigo) configured in CI secrets; local/unsigned builds remain usable with SmartScreen warning.
- **macOS Developer ID Signing & Apple Notarization:** Requires paid Apple Developer Program account + `APPLE_CERTIFICATE`, `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` secrets (currently ad-hoc signed `"-"`).
- **Tauri Auto-Updater Signing:** Requires `TAURI_SIGNING_PRIVATE_KEY` matching the `pubkey` in `tauri.conf.json` to emit `latest.json` and `.sig` files.
- **Browser Extension Store Publishing:** Requires Chrome Web Store & Firefox AMO developer accounts.

## Rollback Procedure
- **Git rollback:** Branch `feat/jdm-v1.7-security-hardening` is isolated from `main` (`49ed23a`, tag `v1.6.1`). Returning to `v1.6.1` is a single `git checkout main`.
- **Database rollback:** Upgrading a v1 `jenzo.db` to v2 automatically writes `<data_dir>/jenzo.db.bak-v1` before executing DDL; users downgrading to `v1.6.1` can restore `jenzo.db.bak-v1` over `jenzo.db`. (v2 only adds non-breaking indexes, so `v1.6.1` can also read a v2 DB directly once WAL is checkpointed.)
- **SecretStore rollback:** Settings secrets migrated into the OS vault can be re-entered in `v1.6.1` Settings if a user manually downgrades.
