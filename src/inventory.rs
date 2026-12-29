//! Optional, read-only reconciliation and single-input perturbation tracing for
//! explicitly selected Markdown inventory tables.

use crate::{checks::ExactRat, json::JsonValue as Json, paths::read_bounded_text_file};
use std::{collections::BTreeMap, fs, io::Write, path::Path};

mod dependency;
#[cfg(test)]
mod paired;
mod perturbation;
#[cfg(test)]
mod tests;

pub use dependency::{
    CellDependencyTrace, DiscrepancyDetail, DiscrepancyKind, RoundingPolicy, SourcePassageRef,
    trace_cell_dependencies,
};
pub use perturbation::{
    PerturbationReport, PerturbationRowReport, SensitivityFinding, SourceChange,
    compare_perturbation, compare_perturbation_with_policy,
};

const HEADERS: [[&str; 6]; 3] = [
    ["Item", "Opening", "Used", "Unit", "Remainder", "Note"],
    ["Article", "Initial", "Utilisé", "Unité", "Reste", "Note"],
    ["Artículo", "Inicial", "Usado", "Unidad", "Restante", "Nota"],
];
const LANGUAGE_CODES: [&str; 3] = ["en", "fr", "es"];
const LIMIT: u64 = 4 * 1024 * 1024;
const MAX_TABLE_INDEX: usize = 1000;

/// Optional 1-based table selectors for reading inventory tables inside full Markdown documents.
///
/// When a selector is `None`, the corresponding file must contain only one standalone
/// Markdown inventory table with no surrounding prose or extra tables.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableSelection {
    /// Optional 1-based Markdown table index inside the current source file.
    pub source_table: Option<usize>,
    /// Optional 1-based Markdown table index inside the draft file.
    pub draft_table: Option<usize>,
    /// Optional 1-based Markdown table index inside the prior (`--before`) source file.
    pub before_table: Option<usize>,
}

/// Owned reference to one numeric cell located in a Markdown table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellRef {
    /// Column header label in the table language.
    pub label: &'static str,
    /// 1-based line number in the file.
    pub line: usize,
    /// 1-based column number inside the table.
    pub column: usize,
    /// Raw cell text as displayed in the Markdown table.
    pub raw: String,
    /// Number of displayed fractional decimal places.
    pub decimal_places: usize,
}

impl CellRef {
    /// Serializes this cell reference to JSON.
    #[must_use]
    pub fn to_json(&self) -> Json {
        Json::Object(vec![
            ("line".into(), Json::u64(self.line as u64)),
            ("column".into(), Json::u64(self.column as u64)),
            ("name".into(), Json::string(self.label)),
            ("value".into(), Json::string(&self.raw)),
            (
                "decimal_places".into(),
                Json::u64(self.decimal_places as u64),
            ),
        ])
    }
}

/// Source precedent link for one item contributing to a `Total` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrecedentLink {
    /// Item row key.
    pub key: String,
    /// Source opening cell reference.
    pub opening: CellRef,
    /// Source used cell reference.
    pub used: CellRef,
    /// Exact expected remainder formatted in the table's decimal style.
    pub expected_remainder: String,
}

impl PrecedentLink {
    /// Serializes this precedent link to JSON.
    #[must_use]
    pub fn to_json(&self) -> Json {
        Json::Object(vec![
            ("key".into(), Json::string(&self.key)),
            ("opening".into(), self.opening.to_json()),
            ("used".into(), self.used.to_json()),
            (
                "expected_remainder".into(),
                Json::string(&self.expected_remainder),
            ),
        ])
    }
}

/// Public checked relation for one item row or optional `Total` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowRelation {
    /// Item key or `"Total"`.
    pub key: String,
    /// Shared alphabetic unit across the table.
    pub unit: String,
    /// Supported arithmetic operation (`"opening_minus_used"` or `"sum_expected_item_remainders"`).
    pub operation: &'static str,
    /// Exact expected value formatted in the table's decimal style.
    pub expected: String,
    /// Displayed draft result cell.
    pub displayed: CellRef,
    /// Whether the displayed remainder equals the exact expected value.
    pub remainder_matches: bool,
    /// Whether the draft inputs equal the source inputs (always `true` for `Total`).
    pub inputs_match: bool,
    /// Whether both inputs and displayed result match the selected relation.
    pub matches: bool,
    /// Source `[opening, used]` cells for an item row.
    pub source_inputs: Option<[CellRef; 2]>,
    /// Draft `[opening, used]` cells for an item row.
    pub draft_inputs: Option<[CellRef; 2]>,
    /// Contributing source item precedents for a `Total` row.
    pub precedents: Vec<PrecedentLink>,
    /// Downstream dependent cell keys inside the draft table (for example `["Total"]`).
    pub dependents: Vec<String>,
    /// Exact discrepancy diagnostic distinguishing exact match, display rounding, and real discrepancy.
    pub discrepancy: DiscrepancyDetail,
    /// Supporting non-table source prose passages referencing this key and its inputs.
    pub source_passages: Vec<SourcePassageRef>,
}

/// Summary of a linked comparison between a source table and a draft table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InventoryReport {
    /// Detected language code (`"en"`, `"fr"`, or `"es"`).
    pub language: &'static str,
    /// Shared alphabetic unit across both tables.
    pub unit: String,
    /// Checked row relations in deterministic key order (with optional `Total` last).
    pub relations: Vec<RowRelation>,
    /// `true` when every checked relation matched both inputs and result.
    pub all_match: bool,
}

/// Simpler independent draft-only row arithmetic check result (no source access).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftOnlyRowCheck {
    /// Item key or `"Total"`.
    pub key: String,
    /// Whether `Opening - Used == Remainder` (or `Total == sum(draft remainders)`) holds
    /// using only the values written inside the draft table.
    pub balances_in_draft: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Cell<'a> {
    pub(crate) label: &'static str,
    pub(crate) line: usize,
    pub(crate) column: usize,
    pub(crate) raw: &'a str,
    pub(crate) value: ExactRat,
    pub(crate) places: usize,
}

impl Cell<'_> {
    pub(crate) fn to_ref(self) -> CellRef {
        CellRef {
            label: self.label,
            line: self.line,
            column: self.column,
            raw: self.raw.to_owned(),
            decimal_places: self.places,
        }
    }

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

pub(crate) struct Table<'a> {
    pub(crate) language: usize,
    pub(crate) unit: &'a str,
    pub(crate) rows: BTreeMap<&'a str, Entry<'a>>,
    pub(crate) total: Option<Cell<'a>>,
}

pub(crate) struct Entry<'a> {
    pub(crate) inputs: [Cell<'a>; 2],
    pub(crate) result: Option<Cell<'a>>,
}

pub(crate) fn format_rat(value: ExactRat, language: usize) -> String {
    let scaled = value.num * 1_000_000 / value.den;
    let text = format!("{}.{:06}", scaled / 1_000_000, scaled % 1_000_000);
    let mut text = text.trim_end_matches('0').trim_end_matches('.').to_owned();
    if language != 0 {
        text = text.replace('.', ",");
    }
    text
}

pub(crate) fn language_code(language: usize) -> &'static str {
    LANGUAGE_CODES.get(language).copied().unwrap_or("en")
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

fn is_separator_cells(cols: &[&str]) -> bool {
    !cols.is_empty()
        && cols.iter().all(|s| {
            let dashes = s.trim_matches(':');
            dashes.len() >= 3 && dashes.bytes().all(|b| b == b'-')
        })
}

pub(crate) fn is_pipe_table_line(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.len() >= 2 && trimmed.starts_with('|') && trimmed.ends_with('|')
}

pub(crate) fn fence_marker(line: &str) -> Option<(u8, usize)> {
    let trimmed = line.trim_start();
    let first = *trimmed.as_bytes().first()?;
    if first != b'`' && first != b'~' {
        return None;
    }
    let count = trimmed.bytes().take_while(|&b| b == first).count();
    if count >= 3 {
        Some((first, count))
    } else {
        None
    }
}

fn extract_markdown_table_blocks(text: &str) -> Vec<Vec<(usize, &str)>> {
    let all_lines: Vec<(usize, &str)> = text
        .lines()
        .enumerate()
        .map(|(idx, line)| (idx + 1, line))
        .collect();
    let mut tables = Vec::new();
    let mut open_fence: Option<(u8, usize)> = None;
    let mut idx = 0;
    while idx < all_lines.len() {
        let (_, line) = all_lines[idx];
        if let Some((ch, min_len)) = open_fence {
            let trimmed = line.trim();
            if trimmed.len() >= min_len && trimmed.bytes().all(|b| b == ch) {
                open_fence = None;
            }
            idx += 1;
            continue;
        }
        if let Some(fence) = fence_marker(line) {
            open_fence = Some(fence);
            idx += 1;
            continue;
        }
        if is_pipe_table_line(line) {
            let start = idx;
            while idx < all_lines.len() && is_pipe_table_line(all_lines[idx].1) {
                idx += 1;
            }
            let block = &all_lines[start..idx];
            if block.len() >= 2 {
                let header_cols: Vec<&str> = block[0]
                    .1
                    .trim()
                    .trim_matches('|')
                    .split('|')
                    .map(str::trim)
                    .collect();
                let sep_cols: Vec<&str> = block[1]
                    .1
                    .trim()
                    .trim_matches('|')
                    .split('|')
                    .map(str::trim)
                    .collect();
                if header_cols.len() == sep_cols.len() && is_separator_cells(&sep_cols) {
                    tables.push(block.to_vec());
                }
            }
            continue;
        }
        idx += 1;
    }
    tables
}

/// Counts top-level Markdown pipe-delimited tables outside fenced code blocks.
#[must_use]
pub fn count_markdown_tables(text: &str) -> usize {
    extract_markdown_table_blocks(text).len()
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

pub(crate) fn parse_with_selector(
    text: &str,
    draft: bool,
    table_index: Option<usize>,
) -> Result<Table<'_>, String> {
    if let Some(index) = table_index {
        if index == 0 || index > MAX_TABLE_INDEX {
            return Err(format!(
                "Table index must be between 1 and {MAX_TABLE_INDEX}"
            ));
        }
        let blocks = extract_markdown_table_blocks(text);
        let selected = blocks.get(index - 1).ok_or_else(|| {
            format!(
                "Selected table {index} not found (found {} Markdown table(s))",
                blocks.len()
            )
        })?;
        return parse_lines(selected.iter().copied(), draft);
    }
    let lines = text
        .trim_end()
        .lines()
        .enumerate()
        .skip_while(|(_, s)| s.trim().is_empty())
        .map(|(idx, line)| (idx + 1, line));
    parse_lines(lines, draft)
}

fn parse_lines<'a>(
    mut lines: impl Iterator<Item = (usize, &'a str)>,
    draft: bool,
) -> Result<Table<'a>, String> {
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
    if rule.len() != header.len() || !is_separator_cells(&rule) {
        return Err("Invalid inventory separator".into());
    }
    let mut unit = "";
    let mut rows = BTreeMap::new();
    let mut total = None;
    let mut keys = std::collections::BTreeSet::new();
    for (line_no, line) in lines {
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
    language: usize,
    tolerance: RoundingPolicy,
    expected: ExactRat,
    displayed: Cell<'a>,
    discrepancy: DiscrepancyDetail,
    inputs: Option<([Cell<'a>; 2], [Cell<'a>; 2])>,
    precedents: Vec<PrecedentLink>,
    dependents: Vec<String>,
    source_passages: Vec<SourcePassageRef>,
}

impl Relation<'_> {
    fn inputs_match(&self) -> bool {
        self.inputs
            .is_none_or(|(src, draft)| src.map(|v| v.value) == draft.map(|v| v.value))
    }

    fn remainder_matches(&self) -> bool {
        self.discrepancy.accepted_by(self.tolerance)
    }

    fn matches(&self) -> bool {
        self.inputs_match() && self.remainder_matches()
    }

    fn decimal(&self) -> String {
        format_rat(self.expected, self.language)
    }

    fn to_public(&self) -> RowRelation {
        let operation = if self.inputs.is_some() {
            "opening_minus_used"
        } else {
            "sum_expected_item_remainders"
        };
        let (source_inputs, draft_inputs) = match self.inputs {
            Some(([sa, sb], [da, db])) => (
                Some([sa.to_ref(), sb.to_ref()]),
                Some([da.to_ref(), db.to_ref()]),
            ),
            None => (None, None),
        };
        RowRelation {
            key: self.key.to_owned(),
            unit: self.unit.to_owned(),
            operation,
            expected: self.decimal(),
            displayed: self.displayed.to_ref(),
            remainder_matches: self.remainder_matches(),
            inputs_match: self.inputs_match(),
            matches: self.matches(),
            source_inputs,
            draft_inputs,
            precedents: self.precedents.clone(),
            dependents: self.dependents.clone(),
            discrepancy: self.discrepancy.clone(),
            source_passages: self.source_passages.clone(),
        }
    }

    fn json(&self) -> Json {
        let mut fields = vec![
            ("key".into(), Json::string(self.key)),
            ("unit".into(), Json::string(self.unit)),
            ("expected".into(), Json::string(self.decimal())),
            ("displayed".into(), self.displayed.json()),
            (
                "remainder_matches".into(),
                Json::Bool(self.remainder_matches()),
            ),
            ("matches".into(), Json::Bool(self.matches())),
            ("discrepancy".into(), self.discrepancy.to_json()),
            (
                "dependents".into(),
                Json::Array(self.dependents.iter().map(Json::string).collect()),
            ),
            (
                "source_passages".into(),
                Json::Array(
                    self.source_passages
                        .iter()
                        .map(SourcePassageRef::to_json)
                        .collect(),
                ),
            ),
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
            fields.push((
                "precedents".into(),
                Json::Array(self.precedents.iter().map(PrecedentLink::to_json).collect()),
            ));
        }
        Json::Object(fields)
    }
}

#[cfg(test)]
fn compare<'a>(source: &'a str, draft: &'a str) -> Result<Vec<Relation<'a>>, String> {
    compare_selected(source, draft, None, None, RoundingPolicy::Exact)
}

fn compare_selected<'a>(
    source_text: &'a str,
    draft_text: &'a str,
    source_table: Option<usize>,
    draft_table: Option<usize>,
    tolerance: RoundingPolicy,
) -> Result<Vec<Relation<'a>>, String> {
    let source = parse_with_selector(source_text, false, source_table)
        .map_err(|e| format!("Source: {e}"))?;
    let draft =
        parse_with_selector(draft_text, true, draft_table).map_err(|e| format!("Draft: {e}"))?;
    if source.language != draft.language
        || source.unit != draft.unit
        || source.rows.keys().ne(draft.rows.keys())
    {
        return Err("Source and draft must share the same keys, units and language".into());
    }
    let has_total = draft.total.is_some();
    let mut report = Vec::new();
    let mut precedents = Vec::new();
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
        precedents.push(PrecedentLink {
            key: key.to_owned(),
            opening: opening.to_ref(),
            used: used.to_ref(),
            expected_remainder: format_rat(expected, source.language),
        });
        let displayed = other.result.ok_or("Missing remainder")?;
        let discrepancy = dependency::classify_discrepancy(
            expected,
            displayed.value,
            displayed.places,
            source.language,
        );
        let source_passages = dependency::find_source_passages(
            source_text,
            key,
            &[opening.value, used.value, expected],
        );
        let dependents = if has_total {
            vec!["Total".to_owned()]
        } else {
            Vec::new()
        };
        report.push(Relation {
            key,
            unit: source.unit,
            language: source.language,
            tolerance,
            expected,
            displayed,
            discrepancy,
            inputs: Some((row.inputs, other.inputs)),
            precedents: Vec::new(),
            dependents,
            source_passages,
        });
    }
    if let Some(displayed) = draft.total {
        let discrepancy = dependency::classify_discrepancy(
            sum,
            displayed.value,
            displayed.places,
            source.language,
        );
        let source_passages = dependency::find_source_passages(source_text, "Total", &[sum]);
        report.push(Relation {
            key: "Total",
            unit: source.unit,
            language: source.language,
            tolerance,
            expected: sum,
            displayed,
            discrepancy,
            inputs: None,
            precedents,
            dependents: Vec::new(),
            source_passages,
        });
    }
    Ok(report)
}

/// Compares a selected source inventory table against a selected draft inventory table
/// using exact rational arithmetic.
///
/// # Errors
///
/// Returns a descriptive error string when either document is malformed, ambiguous, uses
/// mixed units or languages, contains formulas or negative balances, or when a requested
/// table index does not exist.
pub fn compare_tables(
    source: &str,
    draft: &str,
    selection: TableSelection,
) -> Result<InventoryReport, String> {
    compare_tables_with_policy(source, draft, selection, RoundingPolicy::Exact)
}

/// Compares a selected source inventory table against a selected draft inventory table
/// under an explicit [`RoundingPolicy`].
///
/// # Errors
///
/// Returns a descriptive error string when either document is malformed, ambiguous, uses
/// mixed units or languages, contains formulas or negative balances, or when a requested
/// table index does not exist.
pub fn compare_tables_with_policy(
    source: &str,
    draft: &str,
    selection: TableSelection,
    tolerance: RoundingPolicy,
) -> Result<InventoryReport, String> {
    let relations = compare_selected(
        source,
        draft,
        selection.source_table,
        selection.draft_table,
        tolerance,
    )?;
    let language = relations
        .first()
        .map_or("en", |r| language_code(r.language));
    let unit = relations
        .first()
        .map_or_else(String::new, |r| r.unit.to_owned());
    let all_match = relations.iter().all(Relation::matches);
    Ok(InventoryReport {
        language,
        unit,
        relations: relations.iter().map(Relation::to_public).collect(),
        all_match,
    })
}

/// Runs the simpler independent draft-only row arithmetic check without looking at any source.
///
/// Each item row checks `Opening - Used == Remainder` using only the draft's own inputs.
/// If a `Total` row is present, it checks `Total == sum(draft item remainders)`.
///
/// # Errors
///
/// Returns a descriptive error string when the draft table is malformed or invalid.
pub fn check_draft_only_rows(
    draft: &str,
    draft_table: Option<usize>,
) -> Result<Vec<DraftOnlyRowCheck>, String> {
    let parsed =
        parse_with_selector(draft, true, draft_table).map_err(|e| format!("Draft: {e}"))?;
    let mut out = Vec::new();
    let mut draft_sum = ExactRat::new(0, 1).ok_or("Cannot initialize draft sum")?;
    for (key, entry) in parsed.rows {
        let [opening, used] = entry.inputs;
        let displayed = entry.result.ok_or("Missing remainder")?;
        let balances_in_draft = opening
            .value
            .checked_sub(used.value)
            .is_some_and(|expected| expected.num >= 0 && expected == displayed.value);
        draft_sum = draft_sum
            .checked_add(displayed.value)
            .ok_or("Draft remainder sum overflow")?;
        out.push(DraftOnlyRowCheck {
            key: key.to_owned(),
            balances_in_draft,
        });
    }
    if let Some(total) = parsed.total {
        out.push(DraftOnlyRowCheck {
            key: "Total".into(),
            balances_in_draft: draft_sum == total.value,
        });
    }
    Ok(out)
}

fn read(path: &str) -> Result<String, String> {
    let file = Path::new(path);
    if !fs::symlink_metadata(file).is_ok_and(|m| m.is_file()) {
        return Err("Choose a regular, non-symlink file".into());
    }
    read_bounded_text_file(file, LIMIT).map_err(|e| e.to_string())
}

struct CliOptions<'a> {
    source: &'a str,
    draft: &'a str,
    before: Option<&'a str>,
    selection: TableSelection,
    cell: Option<&'a str>,
    tolerance: RoundingPolicy,
    json: bool,
}

fn parse_table_flag(raw: &str) -> Result<usize, ()> {
    let parsed = raw.parse::<usize>().map_err(|_| ())?;
    if parsed == 0 || parsed > MAX_TABLE_INDEX {
        return Err(());
    }
    Ok(parsed)
}

fn is_valid_path_arg(arg: &str) -> bool {
    !arg.is_empty() && !arg.starts_with('-') && !arg.chars().any(char::is_control)
}

fn parse_cli_args(args: &[String]) -> Result<CliOptions<'_>, ()> {
    let [flag, source, draft, rest @ ..] = args else {
        return Err(());
    };
    if flag != "--inventory" || !is_valid_path_arg(source) || !is_valid_path_arg(draft) {
        return Err(());
    }
    let mut before: Option<&str> = None;
    let mut selection = TableSelection::default();
    let mut cell: Option<&str> = None;
    let mut tolerance: Option<RoundingPolicy> = None;
    let mut json = false;
    let mut idx = 0;
    while idx < rest.len() {
        match rest[idx].as_str() {
            "--json" => {
                if json {
                    return Err(());
                }
                json = true;
                idx += 1;
            }
            "--before" => {
                let val = rest.get(idx + 1).ok_or(())?;
                if before.is_some() || !is_valid_path_arg(val) {
                    return Err(());
                }
                before = Some(val.as_str());
                idx += 2;
            }
            "--source-table" => {
                let val = rest.get(idx + 1).ok_or(())?;
                if selection.source_table.is_some() {
                    return Err(());
                }
                selection.source_table = Some(parse_table_flag(val)?);
                idx += 2;
            }
            "--draft-table" => {
                let val = rest.get(idx + 1).ok_or(())?;
                if selection.draft_table.is_some() {
                    return Err(());
                }
                selection.draft_table = Some(parse_table_flag(val)?);
                idx += 2;
            }
            "--before-table" => {
                let val = rest.get(idx + 1).ok_or(())?;
                if selection.before_table.is_some() {
                    return Err(());
                }
                selection.before_table = Some(parse_table_flag(val)?);
                idx += 2;
            }
            "--cell" => {
                let val = rest.get(idx + 1).ok_or(())?;
                if cell.is_some()
                    || val.is_empty()
                    || val.len() > 100
                    || val.chars().any(char::is_control)
                {
                    return Err(());
                }
                cell = Some(val.as_str());
                idx += 2;
            }
            "--tolerance" => {
                let val = rest.get(idx + 1).ok_or(())?;
                if tolerance.is_some() {
                    return Err(());
                }
                tolerance = Some(RoundingPolicy::parse(val).ok_or(())?);
                idx += 2;
            }
            _ => return Err(()),
        }
    }
    if selection.before_table.is_some() && before.is_none() {
        return Err(());
    }
    Ok(CliOptions {
        source,
        draft,
        before,
        selection,
        cell,
        tolerance: tolerance.unwrap_or(RoundingPolicy::Exact),
        json,
    })
}

fn render_linked(opts: &CliOptions<'_>, out: &mut impl Write) -> Result<u8, String> {
    let left = read(opts.source).map_err(|e| format!("Source: {e}"))?;
    let right = read(opts.draft).map_err(|e| format!("Draft: {e}"))?;
    let report = compare_selected(
        &left,
        &right,
        opts.selection.source_table,
        opts.selection.draft_table,
        opts.tolerance,
    )?;
    let selected: Vec<&Relation<'_>> = if let Some(target) = opts.cell {
        let filtered: Vec<&Relation<'_>> = report.iter().filter(|r| r.key == target).collect();
        if filtered.is_empty() {
            return Err(format!("Selected cell key '{target}' not found in table"));
        }
        filtered
    } else {
        report.iter().collect()
    };
    let mismatch = selected.iter().any(|r| !r.matches());
    if opts.json {
        let mut fields = vec![
            ("source".into(), Json::string(opts.source)),
            ("draft".into(), Json::string(opts.draft)),
            ("tolerance".into(), Json::string(opts.tolerance.as_str())),
        ];
        if let Some(target) = opts.cell {
            fields.push(("selected_key".into(), Json::string(target)));
        }
        fields.push((
            "relations".into(),
            Json::Array(selected.iter().map(|r| r.json()).collect()),
        ));
        writeln!(out, "{}", Json::Object(fields).to_pretty_string()).map_err(|e| e.to_string())?;
    } else {
        render_linked_text(opts, &selected, out)?;
    }
    Ok(u8::from(mismatch))
}

fn render_linked_text(
    opts: &CliOptions<'_>,
    selected: &[&Relation<'_>],
    out: &mut impl Write,
) -> Result<(), String> {
    writeln!(
        out,
        "Inventory arithmetic only. Review the selected inputs and intent."
    )
    .map_err(|e| e.to_string())?;
    for r in selected {
        let status = if r.matches() {
            if r.discrepancy.is_within_display_rounding() {
                "rounding_match"
            } else {
                "match"
            }
        } else {
            "review"
        };
        let result = r.displayed;
        writeln!(
            out,
            "{status} {} | expected {} {} | displayed {} {} at {}#L{} C{} ({})",
            r.key,
            r.decimal(),
            r.unit,
            result.raw,
            r.unit,
            opts.draft,
            result.line,
            result.column,
            result.label
        )
        .map_err(|e| e.to_string())?;
        if !r.discrepancy.is_exact() {
            writeln!(
                out,
                "  discrepancy: {} (delta {} {})",
                r.discrepancy.kind.as_str(),
                r.discrepancy.delta,
                r.unit
            )
            .map_err(|e| e.to_string())?;
        }
        if let Some(([a, b], [x, y])) = r.inputs {
            writeln!(
                out,
                "  {}#L{} C{} {} {} - C{} {} {}",
                opts.source, a.line, a.column, a.label, a.raw, b.column, b.label, b.raw
            )
            .map_err(|e| e.to_string())?;
            if !r.inputs_match() {
                writeln!(
                    out,
                    "  Draft inputs differ at {}#L{} C{} {} - C{} {}",
                    opts.draft, x.line, x.column, x.raw, y.column, y.raw
                )
                .map_err(|e| e.to_string())?;
            }
            if !r.dependents.is_empty() {
                writeln!(out, "  dependents: {}", r.dependents.join(", "))
                    .map_err(|e| e.to_string())?;
            }
        } else {
            writeln!(out, "  Sum of the expected item remainders above.")
                .map_err(|e| e.to_string())?;
            for p in &r.precedents {
                writeln!(
                    out,
                    "  precedent {}: {}#L{} C{} {} {} - C{} {} {} => {}",
                    p.key,
                    opts.source,
                    p.opening.line,
                    p.opening.column,
                    p.opening.label,
                    p.opening.raw,
                    p.used.column,
                    p.used.label,
                    p.used.raw,
                    p.expected_remainder
                )
                .map_err(|e| e.to_string())?;
            }
        }
        for passage in &r.source_passages {
            writeln!(
                out,
                "  passage {}#L{} [{}]: {}",
                opts.source,
                passage.line,
                passage.matched_values.join(", "),
                passage.excerpt
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn render_perturbation(
    opts: &CliOptions<'_>,
    before_path: &str,
    out: &mut impl Write,
) -> Result<u8, String> {
    let before_text = read(before_path).map_err(|e| format!("Before source: {e}"))?;
    let after_text = read(opts.source).map_err(|e| format!("Source: {e}"))?;
    let draft_text = read(opts.draft).map_err(|e| format!("Draft: {e}"))?;
    let report = compare_perturbation_with_policy(
        &before_text,
        &after_text,
        &draft_text,
        opts.selection,
        opts.tolerance,
    )?;
    perturbation::render_report(
        &report,
        before_path,
        opts.source,
        opts.draft,
        opts.cell,
        opts.json,
        out,
    )
}

pub(crate) fn run(args: &[String], out: &mut impl Write, err: &mut impl Write) -> u8 {
    let usage = "usage: homeworky check --inventory SOURCE.md DRAFT.md [--before OLD_SOURCE.md] [--source-table N] [--draft-table N] [--before-table N] [--cell KEY] [--tolerance exact|display-rounding] [--json]";
    let Ok(opts) = parse_cli_args(args) else {
        let _ = writeln!(err, "{usage}");
        return 2;
    };
    let result = if let Some(before_path) = opts.before {
        render_perturbation(&opts, before_path, out)
    } else {
        render_linked(&opts, out)
    };
    result.unwrap_or_else(|e| {
        let _ = writeln!(err, "Inventory not checked. {e}");
        2
    })
}
