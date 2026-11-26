# Database Schema, Migrations & Recovery (`jenzo.db`)

## SQLite Configuration (`crates/jenzo-core/src/db.rs`)
- `PRAGMA journal_mode = WAL`
- `PRAGMA synchronous = NORMAL`
- `PRAGMA foreign_keys = ON`
- `PRAGMA busy_timeout = 5000`
- Startup integrity gate: `PRAGMA quick_check(1)`

## Schema Version History
- **Version 1 (`v1.0`–`v1.6.1`):** Tables `meta`, `settings`, `categories`, `queues`, `downloads`, `grabber_projects`; indexes `downloads_status`, `downloads_queue`.
- **Version 2 (`v1.7.0`):**
  - Pre-migration automatic online backup (`VACUUM INTO <path>.bak-v1`) with owner-only ACL.
  - Added `downloads_url ON downloads(url)` for fast duplicate URL lookups.
  - Added `downloads_trashed_added ON downloads(trashed, added_at DESC)` for fast active/trash list queries.

## Secrets Policy in SQLite
- `settings` (`key = 'settings'`): `huggingFace.token` and `proxy.password` are always stored as `""`.
- `downloads.request`: `cookies`, `auth.password`, `proxy.password`, `context.cookies`, and sensitive headers (`Authorization`, `Proxy-Authorization`, `Cookie`, `X-Api-Key`, `X-Auth-Token`) are stripped before write and held in `SecretStore`.
- `grabber_projects.config`: `cookies` and `login.password` are stripped before write and held in `SecretStore`.

## Backup & Corruption Recovery
1. On graceful shutdown (`Core::shutdown`), WAL is checkpointed (`PRAGMA wal_checkpoint(TRUNCATE)`) and an atomic online backup is written via `VACUUM INTO <data_dir>/backups/jenzo-<timestamp>.db` (retaining the 3 most recent backups).
2. If `Db::open()` encounters an unreadable file or failed `PRAGMA quick_check(1)`:
   - The corrupt database is quarantined to `jenzo.db.corrupt-<timestamp>` (along with removing stale `-wal`/`-shm`).
   - The newest backup in `<data_dir>/backups/` that passes `PRAGMA quick_check(1)` is restored automatically.
   - If no valid backup exists, a fresh v2 database is initialized and `db.recovered_from_corruption()` flags the event for diagnostics/logging.
