//! Wave 36 regression suite (Issue #19 + documentation/skill consistency):
//! - Keeps README.md crisp with at most 2 embedded desktop screenshots, linking all 6 views
//!   to `docs/screenshots.md`.
//! - Ensures `docs/screenshots.md` and `docs/README.md` reference valid existing assets.
//! - Ensures `skills/homeworky/SKILL.md` and `homeworky-plugin/skills/homeworky/SKILL.md` remain
//!   byte-for-byte identical.
//! - Rejects accidental em dashes (`\u{2014}`) or en dashes (`\u{2013}`) in primary repo docs.

use std::fs;
use std::path::Path;

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn readme_limits_screenshots_to_two_and_links_full_gallery() {
    let readme = fs::read_to_string(repo_root().join("README.md")).expect("read README.md");
    let count = readme.matches("docs/screenshots/").count();
    // Each embedded image uses `[![...](docs/screenshots/...)](docs/screenshots/...)` (2 refs/image).
    assert!(
        count <= 4,
        "README.md should embed at most 2 desktop screenshots (4 URL occurrences), found {count}"
    );
    assert!(readme.contains("docs/screenshots.md"));
    assert!(readme.contains("gui-dark-deliverable.png"));
    assert!(readme.contains("gui-light-drop-cook.png"));
}

#[test]
fn screenshots_gallery_lists_all_six_views_and_docs_index_links_it() {
    let docs_dir = repo_root().join("docs");
    let gallery =
        fs::read_to_string(docs_dir.join("screenshots.md")).expect("read docs/screenshots.md");
    for file in [
        "gui-dark-deliverable.png",
        "gui-light-drop-cook.png",
        "gui-dark-handoff-qa.png",
        "gui-light-profile.png",
        "gui-dark-quick-lessons.png",
        "gui-light-routes.png",
    ] {
        assert!(
            gallery.contains(file),
            "docs/screenshots.md missing reference to {file}"
        );
        assert!(
            docs_dir.join("screenshots").join(file).is_file(),
            "missing screenshot file {file}"
        );
    }

    let docs_readme = fs::read_to_string(docs_dir.join("README.md")).expect("read docs/README.md");
    assert!(docs_readme.contains("screenshots.md"));
}

#[test]
fn skills_are_identical_and_primary_docs_avoid_em_or_en_dashes() {
    let skill_a = fs::read(repo_root().join("skills/homeworky/SKILL.md")).expect("read skill A");
    let skill_b = fs::read(repo_root().join("homeworky-plugin/skills/homeworky/SKILL.md"))
        .expect("read skill B");
    assert_eq!(
        skill_a, skill_b,
        "skills/homeworky/SKILL.md and homeworky-plugin/skills/homeworky/SKILL.md must be identical"
    );

    for rel in [
        "README.md",
        "ROADMAP.md",
        "CHANGELOG.md",
        "docs/README.md",
        "docs/screenshots.md",
        "docs/architecture.md",
        "docs/cli-and-surfaces.md",
        "docs/security.md",
        "docs/output-and-retention.md",
        "docs/support-matrix.md",
        "docs/open-questions.md",
        "docs/design/quick-lessons.md",
        "docs/research/methodology-and-benchmarks.md",
        "skills/homeworky/SKILL.md",
        "homeworky-plugin/skills/homeworky/SKILL.md",
    ] {
        let content = fs::read_to_string(repo_root().join(rel)).expect("read doc");
        assert!(
            !content.contains('\u{2014}') && !content.contains('\u{2013}'),
            "{rel} contains an em or en dash forbidden by AGENTS.md"
        );
    }
}
