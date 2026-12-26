//! Local, best-effort capacity hints. Unknown values stay unknown.
use serde_json::{Value, json};

async fn read_tool(exe: &str, args: &[&str]) -> Option<String> {
    let mut cmd = tokio::process::Command::new(exe);
    cmd.args(args)
        .kill_on_drop(true)
        .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let output = tokio::time::timeout(std::time::Duration::from_secs(4), cmd.output())
        .await
        .ok()?
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

pub async fn capacities() -> Value {
    #[cfg(target_os = "linux")]
    let ram = std::fs::read_to_string("/proc/meminfo").ok().and_then(|m| {
        m.lines()
            .find(|s| s.starts_with("MemTotal:"))?
            .split_whitespace()
            .nth(1)?
            .parse::<u64>()
            .ok()?
            .checked_mul(1024)
    });
    #[cfg(target_os = "macos")]
    let ram = read_tool("/usr/sbin/sysctl", &["-n", "hw.memsize"])
        .await
        .and_then(|s| s.parse::<u64>().ok());
    #[cfg(windows)]
    let ram = read_tool(
        r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
        &[
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory",
        ],
    )
    .await
    .and_then(|s| s.parse::<u64>().ok());
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    let ram = None::<u64>;
    let mut gpus = Vec::new();
    let tool = if cfg!(windows) {
        r"C:\Windows\System32\nvidia-smi.exe"
    } else {
        "/usr/bin/nvidia-smi"
    };
    if let Some(csv) = read_tool(
        tool,
        &[
            "--query-gpu=name,memory.total",
            "--format=csv,noheader,nounits",
        ],
    )
    .await
    {
        for line in csv.lines() {
            if let Some((name, mib)) = line.rsplit_once(',')
                && let Ok(size) = mib.trim().parse::<u64>()
            {
                gpus.push(json!({"name":name.trim(),"bytes":size.saturating_mul(1048576)}));
            }
        }
    }
    #[cfg(target_os = "linux")]
    if let Ok(cards) = std::fs::read_dir("/sys/class/drm") {
        for card in cards.flatten() {
            let device = card.path().join("device");
            if let Ok(v) = std::fs::read_to_string(device.join("mem_info_vram_total"))
                && let Ok(bytes) = v.trim().parse::<u64>()
            {
                gpus.push(json!({"name":card.file_name().to_string_lossy(),"bytes":bytes}));
            }
        }
    }
    json!({"ram":ram,"gpus":gpus})
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn capacities_handle_absent_tools() {
        let report = super::capacities().await;
        assert!(report["gpus"].is_array());
        assert!(report["ram"].is_null() || report["ram"].as_u64().unwrap() > 0);
    }
}
