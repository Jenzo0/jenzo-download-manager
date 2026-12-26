//! Counts new payload bytes observed by JDM, excluding previous checkpoints and protocol overhead.
use super::*;
use std::collections::BTreeMap;

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Usage {
    months: BTreeMap<String, u64>,
    #[serde(skip)]
    changed: bool,
}

impl Core {
    pub(super) fn record_bytes(&self, bytes: u64, limit: u64) {
        if bytes == 0 {
            return;
        }
        let month = chrono::Local::now().format("%Y-%m").to_string();
        let mut usage = self.0.usage.lock();
        let total = usage.months.entry(month).or_default();
        let before = *total;
        *total = total.saturating_add(bytes);
        if before < limit && *total >= limit {
            self.emit(CoreEvent::Notify {
                title: "Monthly download limit reached".into(),
                body: "JDM has reached your payload alert threshold. Downloads are still running."
                    .into(),
            });
        }
        while usage.months.len() > 24 {
            usage.months.pop_first();
        }
        usage.changed = true;
    }

    pub(super) fn flush_usage(&self) -> Result<()> {
        let mut usage = self.0.usage.lock();
        if usage.changed {
            self.0
                .db
                .set_setting("usage_v1", &serde_json::to_string(&*usage)?)?;
            usage.changed = false;
        }
        Ok(())
    }

    pub fn monthly_usage(&self) -> BTreeMap<String, u64> {
        self.0.usage.lock().months.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn quota_alert_fires_once_and_saves() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::start(CoreOptions {
            data_dir: dir.path().into(),
            ipc: false,
            clipboard: false,
        })
        .await
        .unwrap();
        let mut events = core.subscribe();
        for bytes in [4, 7, 8] {
            core.record_bytes(bytes, 10);
        }
        assert!(matches!(events.try_recv(), Ok(CoreEvent::Notify { .. })));
        assert!(events.try_recv().is_err());
        core.flush_usage().unwrap();
        let saved: Usage =
            serde_json::from_str(&core.0.db.get_setting("usage_v1").unwrap().unwrap()).unwrap();
        assert_eq!(saved.months.values().sum::<u64>(), 19);
    }
}
