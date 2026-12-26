//! Exercise the packaged command with no inherited profile or service credentials.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

fn binary() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_homeworky-mcp"));
    cmd.env_clear();
    if let Some(root) = std::env::var_os("SystemRoot") {
        cmd.env("SystemRoot", root);
    }
    cmd
}

#[test]
fn portable_stdio_checks_only() {
    let manifest: Value =
        serde_json::from_str(include_str!("../../../homeworky-plugin/plugin.json")).unwrap();
    assert_eq!(manifest["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        manifest["$schema"],
        "https://agent-plugins.org/schemas/1.1.0/plugin.schema.json"
    );
    let config: Value =
        serde_json::from_str(include_str!("../../../homeworky-plugin/mcp.json")).unwrap();
    assert_eq!(
        config,
        json!({
            "$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
            "mcpServers":{"homeworky":{"type":"stdio","command":"homeworky-mcp","args":["--checks-only"]}}
        })
    );
    let mut child = binary()
        .arg(
            config["mcpServers"]["homeworky"]["args"][0]
                .as_str()
                .unwrap(),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut input = child.stdin.take().unwrap();
    let mut id = 0;
    let mut request = |method: &str, mut params: Value| -> Value {
        id += 1;
        params["_meta"] = json!({"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}});
        let message = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        writeln!(input, "{message}").unwrap();
        input.flush().unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], id);
        reply
    };
    let discovery = request("server/discover", json!({}));
    assert!(
        discovery["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("Checks only")
    );
    let list = request("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["name"], "check");
    let properties = &tools[0]["inputSchema"]["properties"];
    assert!(properties.get("job_id").is_none());
    assert_eq!(
        properties["mode"]["enum"],
        json!(["math", "si_convert", "table"])
    );
    for name in [
        "start", "answer", "resume", "plan", "quiz", "tutor", "status", "receipt",
    ] {
        let reply = request("tools/call", json!({"name":name,"arguments":{}}));
        assert!(reply["error"].is_object(), "{reply}");
    }
    for args in [
        json!({"mode":" Job ","job_id":"synthetic"}),
        json!({"mode":"math","expr":"2+3","job_id":"synthetic"}),
    ] {
        let reply = request("tools/call", json!({"name":"check","arguments":args}));
        assert_eq!(reply["error"]["code"], -32602);
    }
    let reply = request(
        "tools/call",
        json!({"name":"check","arguments":{"mode":"math","expr":"2+3"}}),
    );
    assert_eq!(
        reply["result"]["structuredContent"]["details"]["exact"],
        "5"
    );
    drop(input);
    assert!(child.wait().unwrap().success());
}

#[test]
fn restricted_profile_rejects_scope_changes() {
    for pair in [["--data-dir", "fixture"], ["--http", "127.0.0.1:0"]] {
        let output = binary().args(pair).arg("--checks-only").output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(output.stdout, [] as [u8; 0]);
    }
    let version = binary().arg("--version").output().unwrap();
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        format!("homeworky-mcp {}", env!("CARGO_PKG_VERSION"))
    );
}
