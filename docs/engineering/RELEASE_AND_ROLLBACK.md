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
