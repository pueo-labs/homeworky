//! `homeworky figure`: draw a figure spec from a file.

use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};

use super::{MAX_SPEC_BYTES, example, kind_names, render};
use crate::json::JsonValue;
use crate::paths::write_atomic;

/// One-line usage for help output.
pub const FIGURE_USAGE: &str = "usage: homeworky figure <spec.json | -> [--out <file.svg>] [--json] | figure --list | figure --example <kind>";

/// More than any drawing needs. A longer file is not one of ours.
const MAX_SVG_BYTES: u64 = 16 * 1024 * 1024;

struct Args {
    spec: String,
    out: Option<PathBuf>,
    json: bool,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let (mut spec, mut out, mut json) = (None, None, false);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--out" => {
                out = Some(PathBuf::from(rest.next().ok_or("missing value for --out")?));
            }
            "--json" => json = true,
            a if a.starts_with("--") => return Err(format!("unknown argument '{a}'")),
            a if spec.is_none() => spec = Some(a.to_owned()),
            _ => return Err("only one spec can be drawn at a time".into()),
        }
    }
    Ok(Args {
        spec: spec.ok_or("name a spec file, or - to read from standard input")?,
        out,
        json,
    })
}

fn read_spec<R: BufRead>(name: &str, stdin: &mut R) -> Result<String, String> {
    let limit = MAX_SPEC_BYTES as u64 + 1;
    let mut text = String::new();
    let read = if name == "-" {
        stdin.take(limit).read_to_string(&mut text)
    } else {
        std::fs::File::open(name).and_then(|f| f.take(limit).read_to_string(&mut text))
    };
    read.map_err(|e| format!("cannot read {name}: {e}"))?;
    Ok(text)
}

/// Where the drawing goes: `--out`, or next to the spec with an `.svg` ending.
fn target(args: &Args) -> Result<PathBuf, String> {
    let path = match &args.out {
        Some(p) => p.clone(),
        None if args.spec == "-" => {
            return Err("--out is needed when the spec comes from standard input".into());
        }
        None => Path::new(&args.spec).with_extension("svg"),
    };
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
    {
        return Err("the output file name must end in .svg".into());
    }
    if path == Path::new(&args.spec) {
        return Err("the output would replace the spec; choose another name with --out".into());
    }
    if path.exists() && !is_our_drawing(&path) {
        return Err(format!(
            "{} already exists and was edited or not drawn by homeworky; choose another name with --out",
            path.display()
        ));
    }
    Ok(path)
}

/// Whether `path` is an earlier drawing that nobody edited, which is safe to replace.
fn is_our_drawing(path: &Path) -> bool {
    let mut text = String::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_SVG_BYTES).read_to_string(&mut text))
        .is_ok()
        && super::canvas::is_untouched(&text)
}

/// Runs `homeworky figure`. Returns 0 when drawn, 1 when refused and 2 for wrong usage.
pub fn run_figure_cmd<R: BufRead, W: Write, E: Write>(
    args: &[String],
    stdin: &mut R,
    stdout: &mut W,
    stderr: &mut E,
) -> u8 {
    match args.first().map(String::as_str) {
        Some("--list") if args.len() == 1 => {
            for kind in kind_names() {
                let _ = writeln!(stdout, "{kind}");
            }
            return 0;
        }
        Some("--example") if args.len() == 2 => {
            return if let Some(text) = example(&args[1]) {
                let _ = writeln!(stdout, "{text}");
                0
            } else {
                let _ = writeln!(
                    stderr,
                    "error: unknown kind; the kinds are: {}",
                    kind_names().collect::<Vec<_>>().join(", ")
                );
                2
            };
        }
        _ => {}
    }
    let (args, out) = match parse(args).and_then(|a| target(&a).map(|t| (a, t))) {
        Ok(pair) => pair,
        Err(msg) => {
            let _ = writeln!(stderr, "error: {msg}\n{FIGURE_USAGE}");
            return 2;
        }
    };
    let result = read_spec(&args.spec, stdin).and_then(|text| {
        let fig = render(&text)?;
        write_atomic(&out, fig.svg.as_bytes())
            .map_err(|e| format!("cannot write {}: {e}", out.display()))?;
        Ok(fig)
    });
    match result {
        Ok(fig) if args.json => {
            let report = JsonValue::Object(vec![
                ("kind".into(), JsonValue::string(fig.kind)),
                ("title".into(), JsonValue::string(&fig.title)),
                ("alt".into(), JsonValue::string(&fig.alt)),
                ("path".into(), JsonValue::string(out.to_string_lossy())),
            ]);
            let _ = write!(stdout, "{}", report.to_pretty_string());
            0
        }
        Ok(fig) => {
            let _ = writeln!(stdout, "Wrote {}\nAlt text: {}", out.display(), fig.alt);
            0
        }
        Err(msg) => {
            let _ = writeln!(stderr, "error: {msg}");
            1
        }
    }
}
