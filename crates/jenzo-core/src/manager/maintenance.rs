//! Explicit, read-only library checks and conservative link recovery.
use super::*;
use serde_json::{Value, json};
use std::io::Read;

impl Core {
    /// Never send the saved credentials to a candidate server during a probe.
    pub async fn checked_update(&self, id: &str, patch: ItemPatch) -> Result<DownloadItem> {
        let Some(url) = patch.url.as_deref() else {
            return self.update_item(id, patch);
        };
        let item = self.item(id).context("Unknown download")?;
        if url == item.url {
            return self.update_item(id, patch);
        }
        let new = url::Url::parse(url)?;
        let old = url::Url::parse(&item.url)?;
        anyhow::ensure!(
            matches!(new.scheme(), "http" | "https" | "ftp" | "ftps")
                && new.username().is_empty()
                && new.password().is_none(),
            "Invalid replacement address"
        );
        anyhow::ensure!(
            !item.status.is_active(),
            "Pause the transfer before changing its address"
        );
        anyhow::ensure!(
            new.origin() == old.origin() || !self.item_has_secrets(id),
            "Remove saved credentials before changing servers"
        );
        if item.kind == ItemKind::Http
            && let Some(state) = item.resume.clone()
        {
            let state: jenzo_engine::ResumeState = serde_json::from_value(state)?;
            state.validate()?;
            state.verify_against_disk()?;
            let probe = self
                .0
                .engine
                .probe(&jenzo_engine::DownloadRequest::new(new, &item.save_dir))
                .await?;
            anyhow::ensure!(
                probe.resumable && state.total_size.is_some() && probe.size == state.total_size,
                "Replacement size or range support does not match"
            );
            if let Some(etag) = state.etag.as_ref().filter(|v| !v.starts_with("W/")) {
                anyhow::ensure!(
                    probe.etag.as_ref() == Some(etag),
                    "Replacement ETag does not match"
                );
            } else if let Some(date) = state.last_modified {
                anyhow::ensure!(
                    probe.last_modified == Some(date),
                    "Replacement date does not match"
                );
            }
            // The engine checks overlapping bytes when no usable validator exists.
        }
        let _transition = self.0.lifecycle.lock();
        anyhow::ensure!(
            self.item(id).is_some_and(|v| v.url == item.url
                && v.resume == item.resume
                && !v.status.is_active()),
            "Download changed during verification"
        );
        self.update_item(id, patch)
    }

    pub fn library_report(&self) -> Vec<Value> {
        let mut seen = HashMap::new();
        let mut items = self.items();
        items.sort_by_key(|i| i.added_at);
        items
            .into_iter()
            .filter(|i| !i.trashed)
            .map(|item| {
                let path = item.path();
                let mut row = json!({"id":item.id,"fileName":item.file_name,"status":item.status});
                if item.status == Status::Completed {
                    match std::fs::symlink_metadata(&path) {
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                            row["issue"] = json!("missing")
                        }
                        Ok(meta) if meta.is_file() => {
                            if item.size.is_some_and(|size| size != meta.len()) {
                                row["issue"] = json!("size_mismatch");
                            } else if let Ok(hash) = digest(&path) {
                                if let Some(first) = seen.get(&hash) {
                                    row["duplicateOf"] = json!(first);
                                } else {
                                    seen.insert(hash.clone(), item.id);
                                }
                                row["sha256"] = json!(hash);
                            } else {
                                row["issue"] = json!("unreadable");
                            }
                        }
                        Ok(meta) if meta.is_dir() => row["issue"] = json!("directory"),
                        _ => row["issue"] = json!("unreadable"),
                    }
                } else if matches!(item.status, Status::Paused | Status::Failed)
                    && item.kind == ItemKind::Http
                    && let Some(resume) = item.resume
                {
                    row["checkpointValid"] = json!(
                        serde_json::from_value::<jenzo_engine::ResumeState>(resume)
                            .is_ok_and(|s| s.validate().is_ok() && s.verify_against_disk().is_ok())
                    );
                }
                row
            })
            .collect()
    }
}

fn digest(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 256 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hex::encode(hash.finalize()))
}

pub(super) struct Deletion<'a>(&'a Core, &'a str);
impl<'a> Deletion<'a> {
    pub(super) fn begin(core: &'a Core, id: &'a str) -> Result<Self> {
        let _guard = core.0.lifecycle.lock();
        anyhow::ensure!(
            core.0.state.lock().deleting.insert(id.to_owned()),
            "Deletion in progress"
        );
        Ok(Self(core, id))
    }
}
impl Drop for Deletion<'_> {
    fn drop(&mut self) {
        self.0.0.state.lock().deleting.remove(self.1);
    }
}
