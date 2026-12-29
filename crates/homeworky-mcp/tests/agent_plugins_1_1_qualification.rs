//! Offline Agent Plugins 1.1.0 contract and `--checks-only` stdio MCP qualification suite (#53).
//!
//! Validates the shipped portable package under `homeworky-plugin/` read-only against
//! Agent Plugins 1.1.0 requirements, verifies clean temporary-profile packaging with zero
//! inherited credentials or job stores, exercises every `--checks-only` negative control,
//! and checks exact deterministic parity across `math`, `si_convert`, and `table` modes
//! against the core `homeworky` verification engine.

use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::checks::{ExactRat, convert_si_quantity, eval_exact_arithmetic};
use homeworky::data_checks::{analyze_table_full, parse_delimited_table, parse_markdown_table};
use homeworky_mcp::{MAX_MCP_CHECK_BYTES, SKILL_MD, SKILL_URI};
use serde_json::{Value, json};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn fresh_temp_dir(label: &str) -> PathBuf {
    let n = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("homeworky-ap11-{label}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn isolated_mcp_command(work_dir: &Path, data_dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_homeworky-mcp"));
    cmd.env_clear();
    if let Some(root) = std::env::var_os("SystemRoot") {
        cmd.env("SystemRoot", root);
    }
    cmd.current_dir(work_dir);
    cmd.env("HOME", work_dir);
    cmd.env("USERPROFILE", work_dir);
    cmd.env("HOMEWORKY_DATA_DIR", data_dir);
    cmd
}

struct StdioSession {
    child: Child,
    stdin: Option<ChildStdin>,
    reader: BufReader<ChildStdout>,
    next_id: u64,
}

impl StdioSession {
    fn spawn(work_dir: &Path, data_dir: &Path, args: &[&str]) -> Self {
        let mut child = isolated_mcp_command(work_dir, data_dir)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn homeworky-mcp");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = child.stdout.take().expect("stdout");
        Self {
            child,
            stdin: Some(stdin),
            reader: BufReader::new(stdout),
            next_id: 0,
        }
    }

    fn call(&mut self, method: &str, mut params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {}
        });
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        });
        let stdin = self.stdin.as_mut().expect("session stdin open");
        writeln!(stdin, "{msg}").expect("write json-rpc line");
        stdin.flush().expect("flush json-rpc line");

        let mut line = String::new();
        let bytes = self
            .reader
            .read_line(&mut line)
            .expect("read json-rpc reply");
        assert!(bytes > 0, "unexpected EOF waiting for response to {method}");
        let reply: Value = serde_json::from_str(&line).expect("parse json-rpc reply");
        assert_eq!(reply["id"], id, "reply id mismatch for {method}");
        reply
    }

    fn close(mut self) {
        drop(self.stdin.take());
        let status = self.child.wait().expect("wait for homeworky-mcp");
        assert!(status.success(), "homeworky-mcp exited with {status}");
    }
}

fn is_valid_kebab_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn format_exact_rat(rat: ExactRat) -> String {
    if rat.den == 1 {
        rat.num.to_string()
    } else {
        format!("{}/{}", rat.num, rat.den)
    }
}

fn collect_relative_files(root: &Path, dir: &Path, out: &mut BTreeSet<String>) {
    for entry in fs::read_dir(dir).expect("read directory") {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        if path.is_dir() {
            collect_relative_files(root, &path, out);
        } else if path.is_file() {
            let rel = path
                .strip_prefix(root)
                .expect("strip prefix")
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(rel);
        }
    }
}

#[test]
fn agent_plugins_1_1_manifest_mcp_skill_and_native_shims_contract() {
    let root = repo_root();
    let plugin_dir = root.join("homeworky-plugin");
    let expected_version = env!("CARGO_PKG_VERSION");

    // 1. Exact clean inventory: no hooks directory or hooks.json, no stray artifacts.
    assert!(
        !plugin_dir.join("hooks").exists() && !plugin_dir.join("hooks.json").exists(),
        "Agent Plugins 1.1.0 hooks must stay absent for homeworky"
    );
    let mut files = BTreeSet::new();
    collect_relative_files(&plugin_dir, &plugin_dir, &mut files);
    let expected_files: BTreeSet<String> = [
        ".claude-plugin/plugin.json",
        "mcp.cursor.json",
        "mcp.json",
        "plugin.json",
        "skills/homeworky/SKILL.md",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(
        files, expected_files,
        "unexpected homeworky-plugin file inventory"
    );

    // 2. Portable plugin.json strictly matches Agent Plugins 1.1.0 plugin.schema.json.
    let plugin_raw = fs::read_to_string(plugin_dir.join("plugin.json")).expect("read plugin.json");
    assert!(!plugin_raw.contains('\u{2014}') && !plugin_raw.contains('\u{2013}'));
    let plugin: Value = serde_json::from_str(&plugin_raw).expect("parse plugin.json");
    let plugin_obj = plugin.as_object().expect("plugin.json object");
    let plugin_keys: BTreeSet<&str> = plugin_obj.keys().map(String::as_str).collect();
    assert_eq!(
        plugin_keys,
        BTreeSet::from(["$schema", "description", "license", "name", "version"]),
        "plugin.json must not include legacy schema_version, skills, mcp, or hooks keys"
    );
    assert_eq!(
        plugin["$schema"],
        "https://agent-plugins.org/schemas/1.1.0/plugin.schema.json"
    );
    let name = plugin["name"].as_str().expect("plugin name");
    assert!(is_valid_kebab_name(name) && name == "homeworky");
    assert_eq!(plugin["version"], expected_version);
    assert_eq!(plugin["license"], "Apache-2.0");
    assert_ne!(plugin["description"].as_str().unwrap_or("").trim(), "");

    // 3. Portable mcp.json strictly matches Agent Plugins 1.1.0 mcp.schema.json.
    let mcp_raw = fs::read_to_string(plugin_dir.join("mcp.json")).expect("read mcp.json");
    let mcp: Value = serde_json::from_str(&mcp_raw).expect("parse mcp.json");
    let mcp_obj = mcp.as_object().expect("mcp.json object");
    let mcp_keys: BTreeSet<&str> = mcp_obj.keys().map(String::as_str).collect();
    assert_eq!(mcp_keys, BTreeSet::from(["$schema", "mcpServers"]));
    assert_eq!(
        mcp["$schema"],
        "https://agent-plugins.org/schemas/1.1.0/mcp.schema.json"
    );
    let servers = mcp["mcpServers"].as_object().expect("mcpServers object");
    assert_eq!(
        servers.len(),
        1,
        "portable package must expose one bounded server"
    );
    let srv = servers["homeworky"]
        .as_object()
        .expect("homeworky server object");
    let srv_keys: BTreeSet<&str> = srv.keys().map(String::as_str).collect();
    assert_eq!(srv_keys, BTreeSet::from(["args", "command", "type"]));
    assert_eq!(srv["type"], "stdio");
    assert_eq!(srv["command"], "homeworky-mcp");
    assert_eq!(srv["args"], json!(["--checks-only"]));

    assert_skill_and_native_shims(&root, &plugin_dir, expected_version);
}

fn assert_skill_and_native_shims(root: &Path, plugin_dir: &Path, expected_version: &str) {
    // 4. Skill parity: root SKILL.md == plugin SKILL.md == embedded SKILL_MD.
    let root_skill =
        fs::read_to_string(root.join("skills/homeworky/SKILL.md")).expect("root skill");
    let pkg_skill =
        fs::read_to_string(plugin_dir.join("skills/homeworky/SKILL.md")).expect("pkg skill");
    assert_eq!(
        root_skill, pkg_skill,
        "packaged SKILL.md drifted from skills/homeworky/SKILL.md"
    );
    assert_eq!(
        pkg_skill, SKILL_MD,
        "embedded MCP SKILL_MD drifted from SKILL.md"
    );
    assert!(pkg_skill.starts_with("---\n") || pkg_skill.starts_with("---\r\n"));
    assert!(pkg_skill.contains("name: homeworky"));
    assert!(pkg_skill.contains("license: Apache-2.0"));
    assert!(!pkg_skill.contains('\u{2014}') && !pkg_skill.contains('\u{2013}'));

    // 5. Read-only validation of native shims (kept native, aligned to package version & scope).
    let claude_raw =
        fs::read_to_string(plugin_dir.join(".claude-plugin/plugin.json")).expect("claude shim");
    let claude: Value = serde_json::from_str(&claude_raw).expect("parse claude shim");
    assert_eq!(claude["name"], "homeworky");
    assert_eq!(claude["version"], expected_version);
    assert_eq!(claude["license"], "Apache-2.0");
    assert_eq!(claude["skills"], json!(["../skills/homeworky"]));
    assert_eq!(claude["mcpServers"], "../mcp.json");
    assert!(
        plugin_dir
            .join(".claude-plugin")
            .join(claude["mcpServers"].as_str().expect("mcpServers path"))
            .is_file()
    );

    let cursor_raw = fs::read_to_string(plugin_dir.join("mcp.cursor.json")).expect("cursor shim");
    let cursor: Value = serde_json::from_str(&cursor_raw).expect("parse cursor shim");
    let cursor_srv = &cursor["mcpServers"]["homeworky"];
    assert_eq!(cursor_srv["command"], "homeworky-mcp");
    assert_eq!(cursor_srv["args"], json!(["--checks-only"]));
    assert_eq!(cursor_srv["transport"], "stdio");
    assert_eq!(cursor_srv["env"], json!({}));
    assert_eq!(cursor_srv["protocolVersion"], "2026-07-28");
}

#[test]
fn clean_temp_profile_checks_only_stdio_capabilities_negative_controls_and_zero_disk_writes() {
    let root = repo_root();
    let profile_dir = fresh_temp_dir("clean-profile");
    let installed_pkg = profile_dir.join("plugins/homeworky");
    let isolated_data = profile_dir.join("never-created-data-dir");

    // Copy the portable plugin layout into a clean temporary profile (excluding native dot-dir).
    fs::create_dir_all(installed_pkg.join("skills/homeworky")).expect("mkdir skills");
    fs::copy(
        root.join("homeworky-plugin/plugin.json"),
        installed_pkg.join("plugin.json"),
    )
    .expect("copy plugin.json");
    fs::copy(
        root.join("homeworky-plugin/mcp.json"),
        installed_pkg.join("mcp.json"),
    )
    .expect("copy mcp.json");
    fs::copy(
        root.join("homeworky-plugin/skills/homeworky/SKILL.md"),
        installed_pkg.join("skills/homeworky/SKILL.md"),
    )
    .expect("copy SKILL.md");

    let mcp_cfg: Value =
        serde_json::from_str(&fs::read_to_string(installed_pkg.join("mcp.json")).expect("read"))
            .expect("parse copied mcp.json");
    let args: Vec<&str> = mcp_cfg["mcpServers"]["homeworky"]["args"]
        .as_array()
        .expect("args array")
        .iter()
        .map(|v| v.as_str().expect("arg string"))
        .collect();
    assert_eq!(args, vec!["--checks-only"]);

    let mut session = StdioSession::spawn(&profile_dir, &isolated_data, &args);

    // Discovery must expose tools/resources/extensions only, never sampling or roots.
    let discover = session.call("server/discover", json!({}));
    let discover_text = discover.to_string();
    assert!(
        discover_text.contains("homeworky-mcp"),
        "discover response missing server name: {discover_text}"
    );
    assert!(
        discover_text.contains(env!("CARGO_PKG_VERSION")),
        "discover response missing server version: {discover_text}"
    );
    assert!(
        discover["result"]["instructions"]
            .as_str()
            .unwrap_or("")
            .contains("Checks only"),
        "discover missing checks-only instructions: {discover_text}"
    );
    assert!(
        !discover_text.contains("sampling"),
        "sampling must stay absent"
    );
    assert!(!discover_text.contains("roots"), "roots must stay absent");
    let caps = discover["result"]["capabilities"]
        .as_object()
        .expect("capabilities");
    assert!(caps.contains_key("tools"));
    assert!(caps.contains_key("resources"));
    assert!(caps.contains_key("extensions"));

    assert_checks_only_skills_and_negative_controls(&mut session);

    session.close();

    // No job store or data directory was created anywhere in the clean profile.
    assert!(
        !isolated_data.exists(),
        "checks-only mode must never create HOMEWORKY_DATA_DIR"
    );
    assert!(
        !profile_dir.join(".homeworky").exists(),
        "checks-only mode must never create .homeworky"
    );
    let _ = fs::remove_dir_all(&profile_dir);
}

fn assert_checks_only_skills_and_negative_controls(session: &mut StdioSession) {
    // SEP-2640 skills/* and resources/read serve exact bundled SKILL.md and fail closed on unknown URIs.
    let skills = session.call("skills/list", json!({}));
    assert_eq!(skills["result"]["skills"].as_array().map(Vec::len), Some(1));
    let skill_get = session.call("skills/get", json!({"uri": SKILL_URI}));
    assert_eq!(skill_get["result"]["skill"]["uri"], SKILL_URI);
    let bad_skill = session.call("skills/get", json!({"uri": "homeworky://skills/other"}));
    assert!(bad_skill["error"].is_object());

    let res_read = session.call("resources/read", json!({"uri": SKILL_URI}));
    assert_eq!(res_read["result"]["contents"][0]["text"], SKILL_MD);
    let bad_res = session.call("resources/read", json!({"uri": "file:///etc/passwd"}));
    assert!(bad_res["error"].is_object());

    // Only `check` is exposed, without `job_id`, limited to math/si_convert/table.
    let list = session.call("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().expect("tools list");
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["name"], "check");
    let props = &tools[0]["inputSchema"]["properties"];
    assert!(props.get("job_id").is_none());
    assert_eq!(
        props["mode"]["enum"],
        json!(["math", "si_convert", "table"])
    );

    // Negative controls: every job verb and forbidden check mode/arg must fail closed.
    for tool_name in [
        "plan", "start", "status", "answer", "resume", "receipt", "quiz", "tutor",
    ] {
        let reply = session.call("tools/call", json!({"name": tool_name, "arguments": {}}));
        assert!(reply["error"].is_object(), "{tool_name} must be rejected");
    }

    let oversized = "1+".repeat(MAX_MCP_CHECK_BYTES / 2 + 10) + "1";
    for bad_args in [
        json!({"mode": "job", "job_id": "lab-1"}),
        json!({"mode": " JOB "}),
        json!({"mode": "math", "expr": "(18 + 6) / 4 - 2", "job_id": "lab-1"}),
        json!({"mode": "si_convert", "value": "2500", "from_unit": "m", "to_unit": "km", "job_id": "lab-1"}),
        json!({"mode": "table", "table_text": "x,y\n1,2\n2,4\n", "job_id": "lab-1"}),
        json!({"mode": "code", "expr": "print(1)"}),
        json!({"mode": "inventory", "expr": "a"}),
        json!({"mode": "math", "expr": oversized}),
        json!({"mode": "si_convert", "value": "5", "from_unit": "kg", "to_unit": "s"}),
        json!({"mode": "table", "table_text": "x,y\n1,2\n2,4\n", "x_col": "x"}),
        json!({"mode": "table", "table_text": "a,b\n1,2\n2,3\n", "welch_a": "a"}),
    ] {
        let reply = session.call(
            "tools/call",
            json!({"name": "check", "arguments": bad_args}),
        );
        assert_eq!(
            reply["error"]["code"], -32602,
            "expected invalid_params (-32602), got {reply}"
        );
    }
}

#[test]
fn checks_only_stdio_deterministic_math_si_and_table_parity_with_core_engine() {
    let profile_dir = fresh_temp_dir("parity");
    let isolated_data = profile_dir.join("no-store");
    let mut session = StdioSession::spawn(&profile_dir, &isolated_data, &["--checks-only"]);

    // 1. Exact math parity (including the #53 documented expression `(18 + 6) / 4 - 2` == 4).
    for expr in ["(18 + 6) / 4 - 2", "7 / 2 + 1 / 4", "2.5e3 * 4"] {
        let core_exact = format_exact_rat(eval_exact_arithmetic(expr).expect("core eval"));
        let reply = session.call(
            "tools/call",
            json!({"name": "check", "arguments": {"mode": "math", "expr": expr}}),
        );
        let sc = &reply["result"]["structuredContent"];
        assert_eq!(sc["mode"], "math");
        assert_eq!(sc["passed"], true);
        assert_eq!(sc["details"]["exact"], core_exact);
    }

    // 2. Exact SI dimensional conversion parity.
    for (value, from_u, to_u) in [("2500", "m", "km"), ("100", "cm", "m")] {
        let parsed = ExactRat::parse(value).expect("parse rat");
        let core_exact =
            format_exact_rat(convert_si_quantity(parsed, from_u, to_u).expect("core convert"));
        let reply = session.call(
            "tools/call",
            json!({
                "name": "check",
                "arguments": {
                    "mode": "si_convert",
                    "value": value,
                    "from_unit": from_u,
                    "to_unit": to_u
                }
            }),
        );
        let sc = &reply["result"]["structuredContent"];
        assert_eq!(sc["mode"], "si_convert");
        assert_eq!(sc["passed"], true);
        assert_eq!(sc["details"]["exact"], core_exact);
    }

    // 3. Markdown table + OLS regression parity.
    let md_table = "| x | y |\n| --- | --- |\n| 1 | 3 |\n| 2 | 5 |\n| 3 | 7 |\n| 4 | 9 |\n";
    let parsed_md = parse_markdown_table(md_table).expect("parse md table");
    let core_md = analyze_table_full(&parsed_md, Some("x"), Some("y"), None, None);
    let md_reply = session.call(
        "tools/call",
        json!({
            "name": "check",
            "arguments": {
                "mode": "table",
                "table_text": md_table,
                "x_col": "x",
                "y_col": "y"
            }
        }),
    );
    let md_sc = &md_reply["result"]["structuredContent"];
    assert_eq!(md_sc["mode"], "table");
    assert_eq!(md_sc["passed"], true);
    assert_eq!(
        md_sc["summary"].as_str().expect("summary"),
        core_md.format_verified_summary().trim()
    );

    // 4. CSV table + Welch two-sample t-test parity.
    let csv_table = "ctrl,treat\n10,15\n12,17\n11,16\n13,18\n";
    let parsed_csv = parse_delimited_table(csv_table, ',').expect("parse csv");
    let core_csv = analyze_table_full(&parsed_csv, None, None, Some("ctrl"), Some("treat"));
    let csv_reply = session.call(
        "tools/call",
        json!({
            "name": "check",
            "arguments": {
                "mode": "table",
                "table_text": csv_table,
                "welch_a": "ctrl",
                "welch_b": "treat"
            }
        }),
    );
    let csv_sc = &csv_reply["result"]["structuredContent"];
    assert_eq!(csv_sc["mode"], "table");
    assert_eq!(csv_sc["passed"], true);
    assert_eq!(
        csv_sc["summary"].as_str().expect("summary"),
        core_csv.format_verified_summary().trim()
    );

    session.close();
    assert!(!isolated_data.exists());
    let _ = fs::remove_dir_all(&profile_dir);
}

#[test]
fn checks_only_cli_refuses_http_data_dir_and_unknown_flags_in_any_order() {
    let profile_dir = fresh_temp_dir("cli-refusals");
    let isolated_data = profile_dir.join("no-store");

    for args in [
        vec!["--checks-only", "--data-dir", "fixture"],
        vec!["--data-dir", "fixture", "--checks-only"],
        vec!["--checks-only", "--http", "127.0.0.1:0"],
        vec!["--http", "127.0.0.1:0", "--checks-only"],
        vec!["--checks-only", "--http", "0.0.0.0:8765"],
        vec!["--checks-only", "--data-dir=fixture"],
        vec!["--checks-only", "--http=127.0.0.1:0"],
        vec!["--checks-only", "--unknown-flag"],
    ] {
        let output = isolated_mcp_command(&profile_dir, &isolated_data)
            .args(&args)
            .output()
            .expect("run homeworky-mcp");
        assert_eq!(
            output.status.code(),
            Some(2),
            "expected exit 2 for {args:?}, got {:?}",
            output.status
        );
        assert!(
            output.stdout.is_empty(),
            "refused invocation {args:?} must write nothing to stdout"
        );
        assert!(
            !output.stderr.is_empty(),
            "refused invocation {args:?} must explain rejection on stderr"
        );
    }

    assert!(!isolated_data.exists());
    let _ = fs::remove_dir_all(&profile_dir);
}
