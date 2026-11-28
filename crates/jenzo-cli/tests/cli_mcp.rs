//! Integration tests for the `jdm` CLI binary and safe opt-in MCP stdio server.

use std::io::Write;
use std::process::{Command, Stdio};

fn jdm_bin() -> &'static str {
    env!("CARGO_BIN_EXE_jdm")
}

#[test]
fn cli_help_and_version_succeed() {
    let help = Command::new(jdm_bin()).arg("--help").output().unwrap();
    assert!(help.status.success(), "jdm --help failed");
    let stdout = String::from_utf8_lossy(&help.stdout);
    assert!(stdout.contains("add"), "{stdout}");
    assert!(stdout.contains("mcp"), "{stdout}");

    let ver = Command::new(jdm_bin()).arg("--version").output().unwrap();
    assert!(ver.status.success(), "jdm --version failed");
    let vout = String::from_utf8_lossy(&ver.stdout);
    assert!(vout.contains(env!("CARGO_PKG_VERSION")), "{vout}");
}

#[test]
fn mcp_stdio_exposes_only_safe_tools_and_blocks_unsafe_schemes() {
    let mut child = Command::new(jdm_bin())
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let input = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"add_download","arguments":{"url":"file:///etc/passwd"}}}"#,
        "\n"
    );
    {
        let stdin = child.stdin.as_mut().unwrap();
        stdin.write_all(input.as_bytes()).unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "jdm mcp exited with {:?}: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    let lines: Vec<serde_json::Value> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("valid JSON-RPC line"))
        .collect();
    assert_eq!(lines.len(), 3, "expected 3 JSON-RPC responses: {lines:?}");

    // 1. Initialize response
    assert_eq!(lines[0]["result"]["protocolVersion"], "2024-11-05");

    // 2. Tools list must expose only safe tools (never shell/settings/cookies)
    let tools = lines[1]["result"]["tools"].as_array().unwrap();
    assert!(tools.len() >= 6);
    for tool in tools {
        let name = tool["name"].as_str().unwrap_or_default();
        assert!(
            !name.contains("exec")
                && !name.contains("shell")
                && !name.contains("cookie")
                && !name.contains("secret")
                && !name.contains("setting"),
            "unexpected privileged MCP tool exposed: {name}"
        );
    }

    // 3. file:// scheme must be rejected before contacting any daemon
    assert!(
        lines[2]["error"].is_object() || lines[2]["result"]["isError"] == serde_json::json!(true),
        "expected MCP rejection for file:// URL, got: {}",
        lines[2]
    );
}
