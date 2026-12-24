//! The desktop entry and the command line must agree: launchers pass files for `%F`, and Wayland
//! finds the entry through the window's application ID.

use std::ffi::OsString;
use std::path::PathBuf;

use homeworky_gui::{LaunchArgs, XDG_APP_ID, parse_launch_args};

const DESKTOP_ENTRY: &str = include_str!("../assets/homeworky.desktop");

fn parse(args: &[&str]) -> Result<LaunchArgs, String> {
    parse_launch_args(args.iter().map(OsString::from))
}

#[test]
fn desktop_entry_names_the_window_application_id() {
    assert!(
        DESKTOP_ENTRY
            .lines()
            .any(|line| line == format!("StartupWMClass={XDG_APP_ID}"))
    );
}

#[test]
fn files_from_a_launcher_are_staged_not_rejected() {
    assert!(DESKTOP_ENTRY.lines().any(|l| l == "Exec=homeworky-gui %F"));
    let args = parse(&["/tmp/essay one.md", "--data-dir", "/tmp/d", "brief.pdf"]).unwrap();
    assert_eq!(
        args.files,
        [
            PathBuf::from("/tmp/essay one.md"),
            PathBuf::from("brief.pdf")
        ]
    );
    assert_eq!(args.data_dir, Some(PathBuf::from("/tmp/d")));
}

#[test]
fn options_are_still_checked() {
    assert_eq!(
        parse(&["--dat-dir", "x"]).unwrap_err(),
        "unknown argument '--dat-dir'"
    );
    assert_eq!(
        parse(&["--data-dir"]).unwrap_err(),
        "missing value for --data-dir"
    );
    assert_eq!(
        parse(&["--", "--notes.md"]).unwrap().files,
        [PathBuf::from("--notes.md")]
    );
    assert!(parse(&["-h"]).unwrap().help);
}
