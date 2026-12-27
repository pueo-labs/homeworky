//! Optional, read-only reconciliation of two explicitly selected inventory tables.
use crate::{checks::ExactRat, json::JsonValue as Json, paths::read_bounded_text_file};
use std::{collections::BTreeMap, fs, io::Write, path::Path};

#[cfg(test)]
mod paired;
#[cfg(test)]
mod tests;

const HEADERS: [[&str; 6]; 3] = [
    ["Item", "Opening", "Used", "Unit", "Remainder", "Note"],
    ["Article", "Initial", "Utilisé", "Unité", "Reste", "Note"],
    ["Artículo", "Inicial", "Usado", "Unidad", "Restante", "Nota"],
];
const LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy)]
struct Cell<'a> {
    label: &'static str,
    line: usize,
    column: usize,
    raw: &'a str,
    value: ExactRat,
    places: usize,
}

impl Cell<'_> {
    fn json(&self) -> Json {
        Json::Object(vec![
            ("line".into(), Json::u64(self.line as u64)),
            ("column".into(), Json::u64(self.column as u64)),
            ("name".into(), Json::string(self.label)),
            ("value".into(), Json::string(self.raw)),
            ("decimal_places".into(), Json::u64(self.places as u64)),
        ])
    }
}

struct Table<'a> {
    language: usize,
    unit: &'a str,
    rows: BTreeMap<&'a str, Entry<'a>>,
    total: Option<Cell<'a>>,
}

struct Entry<'a> {
    inputs: [Cell<'a>; 2],
    result: Option<Cell<'a>>,
}

fn cells(line: &str) -> Result<Vec<&str>, String> {
    let body = line
        .trim()
        .strip_prefix('|')
        .and_then(|s| s.strip_suffix('|'))
        .ok_or("Expected one pipe-delimited Markdown table")?;
    if body.matches('|').count() >= 6 {
        return Err("Too many inventory columns".into());
    }
    Ok(body.split('|').map(str::trim).collect())
}

// Accept only plain nonnegative amounts in the selected table language.
// ExactRat also accepts expressions such as fractions, so validate first.
fn quantity(raw: &str, language: usize) -> Option<(ExactRat, usize)> {
    let separator = if language == 0 { '.' } else { ',' };
    let (whole, frac) = match raw.split_once(separator) {
        Some((_, "")) => return None,
        Some(parts) => parts,
        None => (raw, ""),
    };
    if whole.is_empty()
        || whole.len() > 12
        || frac.len() > 6
        || !whole
            .bytes()
            .chain(frac.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    Some((ExactRat::parse(&raw.replace(',', "."))?, frac.len()))
}

fn parse(text: &str, draft: bool) -> Result<Table<'_>, String> {
    let mut lines = text
        .trim_end()
        .lines()
        .enumerate()
        .skip_while(|(_, s)| s.trim().is_empty());
    let header = cells(lines.next().ok_or("Missing table")?.1)?;
    let required = if draft { 5 } else { 4 };
    let language = HEADERS
        .iter()
        .position(|names| {
            (required..=required + 1).contains(&header.len())
                && names[..required].iter().all(|name| header.contains(name))
                && (header.len() == required || header.contains(&names[5]))
        })
        .ok_or("Use the documented inventory headers once each, in one language")?;
    let names = HEADERS[language];
    let col = |idx: usize| header.iter().position(|v| *v == names[idx]).unwrap_or(0);
    let rule = cells(lines.next().ok_or("Missing separator")?.1)?;
    if rule.len() != header.len()
        || !rule.iter().all(|s| {
            let dashes = s.trim_matches(':');
            dashes.len() >= 3 && dashes.bytes().all(|b| b == b'-')
        })
    {
        return Err("Invalid inventory separator".into());
    }
    let mut unit = "";
    let mut rows = BTreeMap::new();
    let mut total = None;
    let mut keys = std::collections::BTreeSet::new();
    for (idx, line) in lines {
        let line_no = idx + 1;
        let row = cells(line)?;
        if row.len() != header.len() {
            return Err(format!("Wrong cell count on line {line_no}"));
        }
        let key = row[col(0)];
        if key.is_empty()
            || key.len() > 100
            || !key
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' '))
            || !keys.insert(key.to_lowercase())
        {
            return Err(format!(
                "Missing, ambiguous or duplicate key on line {line_no}"
            ));
        }
        let u = row[col(3)];
        if u.is_empty()
            || u.len() > 16
            || !u.chars().all(char::is_alphabetic)
            || (!unit.is_empty() && unit != u)
        {
            return Err(format!("Missing or mixed units on line {line_no}"));
        }
        unit = u;
        let number = |role: usize| {
            let raw = row[col(role)];
            let (value, places) = quantity(raw, language).ok_or_else(|| {
                format!("Expected a decimal on line {line_no} in {}", names[role])
            })?;
            Ok::<_, String>(Cell {
                label: names[role],
                line: line_no,
                column: col(role) + 1,
                raw,
                value,
                places,
            })
        };
        let result = draft.then(|| number(4)).transpose()?;
        if key.eq_ignore_ascii_case("total") {
            if !draft || key != "Total" || !row[col(1)].is_empty() || !row[col(2)].is_empty() {
                return Err("Only the draft may have a Total with blank input cells".into());
            }
            total = result;
        } else {
            if rows.len() >= 1000 {
                return Err("At most 1000 inventory items".into());
            }
            rows.insert(
                key,
                Entry {
                    inputs: [number(1)?, number(2)?],
                    result,
                },
            );
        }
    }
    if rows.is_empty() {
        return Err("No inventory items".into());
    }
    Ok(Table {
        language,
        unit,
        rows,
        total,
    })
}

struct Relation<'a> {
    key: &'a str,
    unit: &'a str,
    expected: ExactRat,
    displayed: Cell<'a>,
    inputs: Option<([Cell<'a>; 2], [Cell<'a>; 2])>,
}

impl Relation<'_> {
    fn inputs_match(&self) -> bool {
        self.inputs
            .is_none_or(|(src, draft)| src.map(|v| v.value) == draft.map(|v| v.value))
    }
    fn matches(&self) -> bool {
        self.inputs_match() && self.expected == self.displayed.value
    }
    // All quantities have at most six places. The row and magnitude bounds
    // leave room for an exact scaled sum without rounding.
    fn decimal(&self) -> String {
        let scaled = self.expected.num * 1_000_000 / self.expected.den;
        let text = format!("{}.{:06}", scaled / 1_000_000, scaled % 1_000_000);
        let mut text = text.trim_end_matches('0').trim_end_matches('.').to_owned();
        if self.displayed.label != HEADERS[0][4] {
            text = text.replace('.', ",");
        }
        text
    }
    fn json(&self) -> Json {
        let mut fields = vec![
            ("key".into(), Json::string(self.key)),
            ("unit".into(), Json::string(self.unit)),
            ("expected".into(), Json::string(self.decimal())),
            ("displayed".into(), self.displayed.json()),
            (
                "remainder_matches".into(),
                Json::Bool(self.expected == self.displayed.value),
            ),
            ("matches".into(), Json::Bool(self.matches())),
        ];
        if let Some((source, draft)) = self.inputs {
            fields.extend([
                ("operation".into(), Json::string("opening_minus_used")),
                (
                    "source_inputs".into(),
                    Json::Array(source.iter().map(Cell::json).collect()),
                ),
                (
                    "draft_inputs".into(),
                    Json::Array(draft.iter().map(Cell::json).collect()),
                ),
                ("inputs_match".into(), Json::Bool(self.inputs_match())),
            ]);
        } else {
            fields.push((
                "operation".into(),
                Json::string("sum_expected_item_remainders"),
            ));
        }
        Json::Object(fields)
    }
}

fn compare<'a>(source: &'a str, draft: &'a str) -> Result<Vec<Relation<'a>>, String> {
    let source = parse(source, false).map_err(|e| format!("Source: {e}"))?;
    let draft = parse(draft, true).map_err(|e| format!("Draft: {e}"))?;
    if source.language != draft.language
        || source.unit != draft.unit
        || source.rows.keys().ne(draft.rows.keys())
    {
        return Err("Source and draft must share the same keys, units and language".into());
    }
    let mut report = Vec::new();
    let mut sum = ExactRat::new(0, 1).ok_or("Cannot initialize sum")?;
    for (key, row) in source.rows {
        let other = &draft.rows[key];
        let [opening, used] = row.inputs;
        let expected = opening
            .value
            .checked_sub(used.value)
            .filter(|x| x.num >= 0)
            .ok_or_else(|| format!("Invalid source balance for {key}"))?;
        sum = sum.checked_add(expected).ok_or("Inventory sum overflow")?;
        report.push(Relation {
            key,
            unit: source.unit,
            expected,
            displayed: other.result.ok_or("Missing remainder")?,
            inputs: Some((row.inputs, other.inputs)),
        });
    }
    if let Some(displayed) = draft.total {
        report.push(Relation {
            key: "Total",
            unit: source.unit,
            expected: sum,
            displayed,
            inputs: None,
        });
    }
    Ok(report)
}

fn read(path: &str) -> Result<String, String> {
    let file = Path::new(path);
    if !fs::symlink_metadata(file).is_ok_and(|m| m.is_file()) {
        return Err("Choose a regular, non-symlink file".into());
    }
    read_bounded_text_file(file, LIMIT).map_err(|e| e.to_string())
}

fn render(source: &str, draft: &str, json: bool, out: &mut impl Write) -> Result<u8, String> {
    let left = read(source).map_err(|e| format!("Source: {e}"))?;
    let right = read(draft).map_err(|e| format!("Draft: {e}"))?;
    let report = compare(&left, &right)?;
    let mismatch = report.iter().any(|r| !r.matches());
    if json {
        let doc = Json::Object(vec![
            ("source".into(), Json::string(source)),
            ("draft".into(), Json::string(draft)),
            (
                "relations".into(),
                Json::Array(report.iter().map(Relation::json).collect()),
            ),
        ]);
        writeln!(out, "{}", doc.to_pretty_string()).map_err(|e| e.to_string())?;
    } else {
        writeln!(
            out,
            "Inventory arithmetic only. Review the selected inputs and intent."
        )
        .map_err(|e| e.to_string())?;
        for r in report {
            let status = if r.matches() { "match" } else { "review" };
            let result = r.displayed;
            writeln!(
                out,
                "{status} {} | expected {} {} | displayed {} {} at {draft}#L{} C{} ({})",
                r.key,
                r.decimal(),
                r.unit,
                result.raw,
                r.unit,
                result.line,
                result.column,
                result.label
            )
            .map_err(|e| e.to_string())?;
            if let Some(([a, b], [x, y])) = r.inputs {
                writeln!(
                    out,
                    "  {source}#L{} C{} {} {} - C{} {} {}",
                    a.line, a.column, a.label, a.raw, b.column, b.label, b.raw
                )
                .map_err(|e| e.to_string())?;
                if !r.inputs_match() {
                    writeln!(
                        out,
                        "  Draft inputs differ at {draft}#L{} C{} {} - C{} {}",
                        x.line, x.column, x.raw, y.column, y.raw
                    )
                    .map_err(|e| e.to_string())?;
                }
            } else {
                writeln!(out, "  Sum of the expected item remainders above.")
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(u8::from(mismatch))
}

pub(crate) fn run(args: &[String], out: &mut impl Write, err: &mut impl Write) -> u8 {
    let usage = "usage: homeworky check --inventory SOURCE.md DRAFT.md [--json]";
    let [flag, source, draft, rest @ ..] = args else {
        let _ = writeln!(err, "{usage}");
        return 2;
    };
    if flag != "--inventory"
        || source.chars().chain(draft.chars()).any(char::is_control)
        || source.starts_with('-')
        || draft.starts_with('-')
        || !(rest.is_empty() || rest == ["--json"])
    {
        let _ = writeln!(err, "{usage}");
        return 2;
    }
    render(source, draft, !rest.is_empty(), out).unwrap_or_else(|e| {
        let _ = writeln!(err, "Inventory not checked. {e}");
        2
    })
}
