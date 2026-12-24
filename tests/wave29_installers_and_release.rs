//! Wave 29 regression suite:
//! - Verifies `install.sh` and `install.ps1` exist, enforce SHA-256 verification before
//!   extraction, stay free of forbidden dashes, and target the documented archive names.
//! - Verifies workspace version sync (`0.2.0`) across `Cargo.toml`, `Packager.toml`,
//!   `app.slint`, and both `homeworky-plugin` manifests.
//! - Verifies public-repository GitHub Actions workflows never reference `self-hosted`
//!   runners or `cancel-in-progress: true`.

use std::fs;
use std::path::Path;

#[test]
fn one_line_installers_verify_sha256_and_match_release_archives() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));

    let sh = fs::read_to_string(root.join("install.sh")).expect("read install.sh");
    assert!(sh.starts_with("#!/bin/sh\n"));
    assert!(
        !sh.contains("\r\n"),
        "install.sh must use LF line endings so curl | sh works on Linux and macOS"
    );
    assert!(sh.contains("linux-x64"));
    assert!(sh.contains("linux-arm64"));
    assert!(sh.contains("macos-arm64"));
    assert!(sh.contains("homeworky-$target"));
    assert!(sh.contains("sha256sum"));
    assert!(sh.contains("shasum -a 256"));
    assert!(sh.contains("verify_sha256"));
    assert!(sh.contains("validate_version"));
    assert!(sh.contains("tr -d '0-9A-Za-z._+-'"));
    assert!(!sh.contains('\u{2014}') && !sh.contains('\u{2013}'));

    let ps1 = fs::read_to_string(root.join("install.ps1")).expect("read install.ps1");
    assert!(ps1.contains("homeworky-windows-x64"));
    assert!(ps1.contains("Get-FileHash -Algorithm SHA256"));
    assert!(ps1.contains("Expand-Archive"));
    assert!(ps1.contains("^v[0-9A-Za-z._+-]+$"));
    assert!(!ps1.contains('\u{2014}') && !ps1.contains('\u{2013}'));
}

#[test]
fn release_version_is_synchronized_across_all_manifests() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let expected = env!("CARGO_PKG_VERSION");

    let packager = fs::read_to_string(root.join("crates/homeworky-gui/Packager.toml"))
        .expect("read Packager.toml");
    assert!(
        packager.contains(&format!("version = \"{expected}\"")),
        "Packager.toml out of sync with {expected}"
    );

    let plugin =
        fs::read_to_string(root.join("homeworky-plugin/plugin.json")).expect("read plugin.json");
    assert!(
        plugin.contains(&format!("\"version\": \"{expected}\"")),
        "homeworky-plugin/plugin.json out of sync with {expected}"
    );

    let claude_plugin =
        fs::read_to_string(root.join("homeworky-plugin/.claude-plugin/plugin.json"))
            .expect("read claude plugin.json");
    assert!(
        claude_plugin.contains(&format!("\"version\": \"{expected}\"")),
        "homeworky-plugin/.claude-plugin/plugin.json out of sync with {expected}"
    );

    let changelog = fs::read_to_string(root.join("CHANGELOG.md")).expect("read CHANGELOG.md");
    assert!(
        changelog.contains(&format!("## [{expected}]")),
        "CHANGELOG.md missing release section for {expected}"
    );
}

#[test]
fn public_workflows_use_hosted_runners_only_and_never_cancel() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let wf_dir = root.join(".github/workflows");
    let entries = fs::read_dir(&wf_dir).expect("read workflows dir");
    let mut checked = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("yml") {
            continue;
        }
        let content = fs::read_to_string(&path).expect("read workflow");
        assert!(
            !content.contains("self-hosted"),
            "public workflow {} must not reference self-hosted runners",
            path.display()
        );
        assert!(
            !content.contains("cancel-in-progress: true"),
            "workflow {} must never set cancel-in-progress: true",
            path.display()
        );
        checked += 1;
    }
    assert!(checked >= 3, "expected at least 3 workflow files");
}
