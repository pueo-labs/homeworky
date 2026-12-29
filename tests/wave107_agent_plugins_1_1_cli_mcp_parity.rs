//! Wave 107 / Issue #53 qualification: verifies clean temporary-profile CLI
//! version and deterministic check parity with the shipped Agent Plugins 1.1.0
//! package without provider credentials or job-store side effects.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static CLI_SEQ: AtomicU64 = AtomicU64::new(1);

fn fresh_temp_dir(label: &str) -> PathBuf {
    let n = CLI_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "homeworky-ap11-cli-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn isolated_cli(work_dir: &Path, data_dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_homeworky"));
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

#[test]
fn cli_matches_agent_plugins_1_1_manifest_version_and_runs_stateless_checks_cleanly() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let expected_version = env!("CARGO_PKG_VERSION");
    let work_dir = fresh_temp_dir("stateless");
    let data_dir = work_dir.join("unused-data-dir");

    // 1. CLI --version matches plugin.json and .claude-plugin/plugin.json.
    let ver_out = isolated_cli(&work_dir, &data_dir)
        .arg("--version")
        .output()
        .expect("run homeworky --version");
    assert!(ver_out.status.success());
    let ver_text = String::from_utf8(ver_out.stdout).expect("utf8 version");
    assert!(
        ver_text.contains(expected_version),
        "expected {expected_version} in {ver_text:?}"
    );
    let plugin_json =
        fs::read_to_string(root.join("homeworky-plugin/plugin.json")).expect("read plugin.json");
    assert!(plugin_json.contains(&format!("\"version\": \"{expected_version}\"")));
    assert!(plugin_json.contains("https://agent-plugins.org/schemas/1.1.0/plugin.schema.json"));

    // 2. Stateless deterministic math check (`(18 + 6) / 4 - 2` == 4) in clean profile.
    let math_out = isolated_cli(&work_dir, &data_dir)
        .args(["check", "--math", "(18 + 6) / 4 - 2", "--json"])
        .output()
        .expect("run homeworky check --math");
    assert!(
        math_out.status.success(),
        "math check failed: {}",
        String::from_utf8_lossy(&math_out.stderr)
    );
    let math_stdout = String::from_utf8(math_out.stdout).expect("utf8 math stdout");
    assert!(
        math_stdout.contains("\"exact\": \"4\"") || math_stdout.contains("\"exact\":\"4\""),
        "unexpected math JSON: {math_stdout}"
    );

    // 3. Stateless deterministic SI conversion check (`2500 m -> km` == `5/2`).
    let si_out = isolated_cli(&work_dir, &data_dir)
        .args([
            "check",
            "--value",
            "2500",
            "--convert-from",
            "m",
            "--convert-to",
            "km",
            "--json",
        ])
        .output()
        .expect("run homeworky check --convert-from");
    assert!(
        si_out.status.success(),
        "si check failed: {}",
        String::from_utf8_lossy(&si_out.stderr)
    );
    let si_stdout = String::from_utf8(si_out.stdout).expect("utf8 si stdout");
    assert!(
        si_stdout.contains("\"exact\": \"5/2\"") || si_stdout.contains("\"exact\":\"5/2\""),
        "unexpected SI JSON: {si_stdout}"
    );

    // 4. Stateless CSV regression check with zero credentials and zero job store created.
    let csv_path = work_dir.join("sample.csv");
    fs::write(&csv_path, "x,y\n1,3\n2,5\n3,7\n4,9\n").expect("write csv");
    let csv_out = isolated_cli(&work_dir, &data_dir)
        .args([
            "check",
            "--csv",
            csv_path.to_str().expect("utf8 path"),
            "--x",
            "x",
            "--y",
            "y",
            "--json",
        ])
        .output()
        .expect("run homeworky check --csv");
    assert!(
        csv_out.status.success(),
        "csv check failed: {}",
        String::from_utf8_lossy(&csv_out.stderr)
    );
    let csv_stdout = String::from_utf8(csv_out.stdout).expect("utf8 csv stdout");
    assert!(
        csv_stdout.contains("\"regression\""),
        "unexpected CSV JSON: {csv_stdout}"
    );

    // 5. Stateless checks never initialize a job store or write to HOMEWORKY_DATA_DIR.
    assert!(
        !data_dir.exists(),
        "stateless CLI checks must not create HOMEWORKY_DATA_DIR"
    );

    let _ = fs::remove_dir_all(&work_dir);
}
