//! Deterministic, pure-function helpers for intake, layout, length, and formatting analysis.
//!
//! No model calls and no network access.

use crate::profile::EducationLevel;
use crate::schema::{OutputMode, RequirementTask, RubricCriterion, SlotStatus};

/// Default words per double-spaced academic page.
pub const DEFAULT_WORDS_PER_PAGE: usize = 250;

/// Extracted document heading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    /// Heading depth (`1`..=`6`).
    pub level: u8,
    /// Cleaned heading text.
    pub text: String,
    /// 1-based line number in the source document.
    pub line: usize,
}

/// Recognized citation style conventions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CitationStyle {
    /// American Psychological Association (APA).
    Apa,
    /// Modern Language Association (MLA).
    Mla,
    /// Chicago Manual of Style.
    Chicago,
    /// IEEE numeric bracket style.
    Ieee,
    /// Harvard author-date style.
    Harvard,
    /// Turabian notes-bibliography style.
    Turabian,
}

impl CitationStyle {
    /// Canonical display label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Apa => "APA",
            Self::Mla => "MLA",
            Self::Chicago => "Chicago",
            Self::Ieee => "IEEE",
            Self::Harvard => "Harvard",
            Self::Turabian => "Turabian",
        }
    }
}

/// Header, name, and date slot requirements detected in an assignment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeaderSlots {
    /// Whether a structured header block is requested.
    pub has_header_block: bool,
    /// Whether a name field or header slot is requested.
    pub has_name_slot: bool,
    /// Whether a date field or header slot is requested.
    pub has_date_slot: bool,
    /// Explicit date format string requested by the assignment, if detected.
    pub detected_date_format: Option<String>,
    /// Ordered list of slot labels detected (for example `["name", "date", "course"]`).
    pub slots: Vec<String>,
}

impl HeaderSlots {
    /// Returns `true` if a course/class slot was detected.
    #[must_use]
    pub fn has_course_slot(&self) -> bool {
        self.slots.iter().any(|s| s == "course")
    }

    /// Returns `true` if an instructor/teacher slot was detected.
    #[must_use]
    pub fn has_instructor_slot(&self) -> bool {
        self.slots.iter().any(|s| s == "instructor")
    }
}

/// Length constraints extracted from an assignment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LengthBounds {
    /// Minimum word count, if stated.
    pub word_min: Option<u64>,
    /// Maximum word count, if stated.
    pub word_max: Option<u64>,
    /// Minimum page count, if stated.
    pub page_min: Option<u64>,
    /// Maximum page count, if stated.
    pub page_max: Option<u64>,
}

/// Counts whitespace-delimited words containing at least one alphanumeric character.
#[must_use]
pub fn count_words(text: &str) -> usize {
    // The JSON of a figure block is a drawing, not prose.
    crate::figures::prose_only(text)
        .split_whitespace()
        .filter(|token| token.chars().any(char::is_alphanumeric))
        .count()
}

/// Counts non-whitespace Unicode scalar values (used for character budgets in unspaced scripts
/// such as Japanese or Chinese).
#[must_use]
pub fn count_chars_no_space(text: &str) -> usize {
    text.chars().filter(|ch| !ch.is_whitespace()).count()
}

/// Estimates fractional page count from a word count and words-per-page rate.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn estimate_pages(word_count: usize, words_per_page: usize) -> f64 {
    let divisor = if words_per_page == 0 {
        DEFAULT_WORDS_PER_PAGE
    } else {
        words_per_page
    };
    word_count as f64 / divisor as f64
}

/// Estimates rounded-up whole page count (`0` when `word_count == 0`).
#[must_use]
pub fn estimate_pages_ceil(word_count: usize, words_per_page: usize) -> usize {
    if word_count == 0 {
        return 0;
    }
    let divisor = if words_per_page == 0 {
        DEFAULT_WORDS_PER_PAGE
    } else {
        words_per_page
    };
    word_count.div_ceil(divisor)
}

/// Words on a full page: fewest and most, by the spacing that the assignment asks for. Both are
/// the same when it is known.
fn words_per_page(assignment: &str) -> (usize, usize) {
    const SINGLE: &[&str] = &[
        "single spac",
        "single line spac",
        "interlineado sencillo",
        "interlineado simple",
        "interligne simple",
        "einzeilig",
    ];
    const DOUBLE: &[&str] = &[
        "double spac",
        "double line spac",
        "interlineado doble",
        "doble espacio",
        "interligne double",
        "double interligne",
        "doppelzeilig",
    ];
    let text = assignment.to_lowercase().replace(['-', '\u{2011}'], " ");
    let has = |names: &[&str]| names.iter().any(|n| text.contains(n));
    match (has(SINGLE), has(DOUBLE)) {
        (true, false) => (500, 500),
        (false, true) => (250, 250),
        _ => (250, 500),
    }
}

/// How a draft misses the stated number of pages.
pub(crate) struct PageGap {
    pub(crate) pages: u64,
    pub(crate) words_per_page: usize,
    pub(crate) bound: u64,
    pub(crate) over: bool,
}

/// `None` while the draft can still fit the stated pages with the spacing it may have.
pub(crate) fn page_gap(
    words: usize,
    rules: &crate::schema::FormatRules,
    assignment: &str,
) -> Option<PageGap> {
    let (fewest, most) = words_per_page(assignment);
    let gap = |words_per_page: usize, bound: u64, over: bool| {
        let pages = estimate_pages_ceil(words, words_per_page) as u64;
        (if over { pages > bound } else { pages < bound }).then_some(PageGap {
            pages,
            words_per_page,
            bound,
            over,
        })
    };
    rules
        .page_count_max
        .and_then(|max| gap(most, max, true))
        .or_else(|| rules.page_count_min.and_then(|min| gap(fewest, min, false)))
}

/// Extracts Markdown ATX headings (`#`..`######`), Setext headings (`===`/`---`),
/// and top-level `Part N:` / `Section N:` lines.
#[must_use]
pub fn extract_headings(text: &str) -> Vec<Heading> {
    let lines: Vec<&str> = text.lines().collect();
    let mut headings = Vec::new();
    let mut in_fence = false;

    for (idx, raw) in lines.iter().enumerate() {
        let trimmed = raw.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }

        // ATX heading: `# Title`
        if trimmed.starts_with('#') {
            let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
            if (1..=6).contains(&hashes) {
                let rest = &trimmed[hashes..];
                if rest.starts_with(' ') || rest.starts_with('\t') {
                    let clean = rest.trim().trim_end_matches('#').trim();
                    if !clean.is_empty() {
                        #[allow(clippy::cast_possible_truncation)]
                        headings.push(Heading {
                            level: hashes as u8,
                            text: clean.to_owned(),
                            line: idx + 1,
                        });
                        continue;
                    }
                }
            }
        }

        // Setext heading: underline on the next line.
        if !trimmed.is_empty()
            && !trimmed.starts_with('|')
            && !trimmed.starts_with('-')
            && idx + 1 < lines.len()
        {
            let next = lines[idx + 1].trim();
            if next.len() >= 3 && next.bytes().all(|b| b == b'=') {
                headings.push(Heading {
                    level: 1,
                    text: trimmed.to_owned(),
                    line: idx + 1,
                });
                continue;
            }
            if next.len() >= 3 && next.bytes().all(|b| b == b'-') {
                headings.push(Heading {
                    level: 2,
                    text: trimmed.to_owned(),
                    line: idx + 1,
                });
            }
        }
    }

    headings
}

/// Detects explicit or in-text citation styles present in `text`, in deterministic priority order.
#[must_use]
pub fn detect_citation_styles(text: &str) -> Vec<CitationStyle> {
    let mut found = Vec::new();
    let tokens: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();

    let has_word = |w: &str| tokens.iter().any(|t| t == w);

    if has_word("apa") {
        push_unique(&mut found, CitationStyle::Apa);
    }
    if has_word("mla") {
        push_unique(&mut found, CitationStyle::Mla);
    }
    if has_word("chicago") {
        push_unique(&mut found, CitationStyle::Chicago);
    }
    if has_word("ieee") {
        push_unique(&mut found, CitationStyle::Ieee);
    }
    if has_word("harvard") {
        push_unique(&mut found, CitationStyle::Harvard);
    }
    if has_word("turabian") {
        push_unique(&mut found, CitationStyle::Turabian);
    }

    // Fallback in-text heuristic when no explicit style name is written.
    if found.is_empty() {
        if has_author_year_citation(text) {
            push_unique(&mut found, CitationStyle::Apa);
        } else if has_author_page_citation(text) {
            push_unique(&mut found, CitationStyle::Mla);
        } else if has_numeric_bracket_citation(text) {
            push_unique(&mut found, CitationStyle::Ieee);
        }
    }

    found
}

fn push_unique<T: PartialEq>(list: &mut Vec<T>, item: T) {
    if !list.contains(&item) {
        list.push(item);
    }
}

fn find_delim_bounded(text: &str, start: usize, close: u8, max_window: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let end = start.saturating_add(max_window).min(bytes.len());
    bytes[start..end].iter().position(|&b| b == close)
}

fn has_author_year_citation(text: &str) -> bool {
    // Pattern like "(Smith, 2024)" or "(Garcia, 1999, p. 12)"
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'('
            && let Some(end_rel) = find_delim_bounded(text, i + 1, b')', 64)
        {
            let inner = &text[i + 1..i + 1 + end_rel];
            if let Some((left, right)) = inner.split_once(',') {
                let left = left.trim();
                let right = right.trim();
                let starts_upper = left.chars().next().is_some_and(char::is_uppercase);
                let has_year = right.split(|c: char| !c.is_ascii_digit()).any(|part| {
                    part.len() == 4 && (part.starts_with("19") || part.starts_with("20"))
                });
                if starts_upper && has_year {
                    return true;
                }
            }
        }
    }
    false
}

fn has_author_page_citation(text: &str) -> bool {
    // Pattern like "(Smith 42)" with no comma and a short page number
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'('
            && let Some(end_rel) = find_delim_bounded(text, i + 1, b')', 64)
        {
            let inner = text[i + 1..i + 1 + end_rel].trim();
            if inner.contains(',') {
                continue;
            }
            let parts: Vec<&str> = inner.split_whitespace().collect();
            if parts.len() == 2 {
                let author = parts[0];
                let page = parts[1];
                let author_ok = author.chars().next().is_some_and(char::is_uppercase)
                    && author.chars().all(|c| c.is_alphabetic() || c == '-')
                    && !is_numbered_thing(author);
                let page_ok =
                    (1..=3).contains(&page.len()) && page.bytes().all(|c| c.is_ascii_digit());
                if author_ok && page_ok {
                    return true;
                }
            }
        }
    }
    false
}

/// Words that carry a number without being an author, such as `(Licence 1)` or `(Grade 9)`.
pub(crate) fn is_numbered_thing(word: &str) -> bool {
    const THINGS: &[&str] = &[
        "licence",
        "license",
        "master",
        "grade",
        "level",
        "year",
        "class",
        "unit",
        "week",
        "day",
        "lab",
        "part",
        "section",
        "chapter",
        "page",
        "table",
        "figure",
        "fig",
        "item",
        "question",
        "problem",
        "exercise",
        "step",
        "stage",
        "phase",
        "task",
        "trial",
        "group",
        "sample",
        "document",
        "doc",
        "source",
        "act",
        "scene",
        "version",
        "model",
        "module",
        "lesson",
        "room",
        "period",
        "appendix",
        "niveau",
        "semestre",
        "annee",
        "partie",
        "chapitre",
        "tableau",
        "exercice",
        "etape",
        "groupe",
        "annexe",
        "essai",
        "tp",
        "td",
        "parte",
        "seccion",
        "capitulo",
        "tabla",
        "figura",
        "pregunta",
        "ejercicio",
        "grado",
        "curso",
        "unidad",
        "tema",
        "nivel",
        "anexo",
        "grupo",
        "documento",
        "bachillerato",
        "klasse",
        "stufe",
        "teil",
        "abschnitt",
        "kapitel",
        "tabelle",
        "abbildung",
        "aufgabe",
        "seite",
        "gruppe",
        "dokument",
        "quelle",
        "anhang",
        "semester",
        "phd",
        "math",
        "physics",
        "chemistry",
        "biology",
        "history",
        "english",
    ];
    THINGS.contains(&fold_latin_diacritics(word).as_str())
}

fn has_numeric_bracket_citation(text: &str) -> bool {
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'['
            && let Some(end_rel) = find_delim_bounded(text, i + 1, b']', 12)
        {
            let inner = text[i + 1..i + 1 + end_rel].trim();
            if !inner.is_empty() && inner.len() <= 3 && inner.bytes().all(|c| c.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

/// Detects header block requirements, name/date/course/instructor slots, and explicit date format.
#[must_use]
pub fn detect_header_slots(text: &str) -> HeaderSlots {
    let lower = text.to_ascii_lowercase();
    let mut out = HeaderSlots::default();
    let mut has_course = false;
    let mut has_instructor = false;

    for line in text.lines() {
        let l = line.trim().to_ascii_lowercase();
        if l.starts_with("name:") || l.starts_with("student name:") || l.starts_with("student:") {
            out.has_name_slot = true;
        }
        if l.starts_with("date:") {
            out.has_date_slot = true;
        }
        if l.starts_with("course:") || l.starts_with("class:") || l.starts_with("period:") {
            has_course = true;
        }
        if l.starts_with("instructor:") || l.starts_with("teacher:") || l.starts_with("professor:")
        {
            has_instructor = true;
        }
    }

    if lower.contains("mla header")
        || lower.contains("standard header")
        || lower.contains("include a header")
        || lower.contains("header with")
        || lower.contains("running head")
        || lower.contains("title page")
        || (out.has_name_slot && out.has_date_slot)
    {
        out.has_header_block = true;
    }

    if lower.contains("mla header") {
        out.has_name_slot = true;
        out.has_date_slot = true;
        has_course = true;
        has_instructor = true;
        out.detected_date_format = Some("D Month YYYY".into());
    }

    if lower.contains("your name")
        || lower.contains("name and date")
        || lower.contains("name, date")
    {
        out.has_name_slot = true;
    }
    if lower.contains("the date") || lower.contains("name and date") || lower.contains("name, date")
    {
        out.has_date_slot = true;
    }

    if text.contains("YYYY-MM-DD") {
        out.detected_date_format = Some("YYYY-MM-DD".into());
    } else if text.contains("MM/DD/YYYY") {
        out.detected_date_format = Some("MM/DD/YYYY".into());
    } else if text.contains("DD/MM/YYYY") {
        out.detected_date_format = Some("DD/MM/YYYY".into());
    } else if text.contains("DD.MM.YYYY") {
        out.detected_date_format = Some("DD.MM.YYYY".into());
    }

    if out.has_name_slot {
        out.slots.push("name".into());
    }
    if out.has_date_slot {
        out.slots.push("date".into());
    }
    if has_course {
        out.slots.push("course".into());
    }
    if has_instructor {
        out.slots.push("instructor".into());
    }

    out
}

/// Parses rubric criteria from Markdown tables or bulleted/numbered rubric lines.
#[must_use]
pub fn parse_rubric_table(text: &str) -> Vec<RubricCriterion> {
    let lines: Vec<&str> = text.lines().collect();
    let table_criteria = parse_markdown_rubric_tables(&lines);
    if !table_criteria.is_empty() {
        return table_criteria;
    }
    parse_bulleted_rubric(&lines)
}

fn parse_markdown_rubric_tables(lines: &[&str]) -> Vec<RubricCriterion> {
    let mut criteria = Vec::new();
    let mut idx = 0;
    while idx + 2 < lines.len() {
        let header = lines[idx].trim();
        let sep = lines[idx + 1].trim();
        if header.starts_with('|') && is_markdown_separator(sep) {
            let cols = split_table_row(header);
            let cols_lower: Vec<String> = cols.iter().map(|c| c.to_ascii_lowercase()).collect();
            let has_rubric_label = cols_lower.iter().any(|c| {
                c.contains("criterion")
                    || c.contains("criteria")
                    || c.contains("critere")
                    || c.contains("criterio")
                    || c.contains("category")
                    || c.contains("rubric")
                    || c.contains("dimension")
                    || c.contains("評価")
                    || c.contains("평가")
            });
            let has_weight_col = cols_lower.iter().any(|c| {
                c.contains("weight")
                    || c.contains("points")
                    || c.contains("pts")
                    || c.contains("peso")
                    || c.contains("poids")
            });
            let first_is_data_id = cols_lower.first().is_some_and(|c| {
                matches!(
                    c.as_str(),
                    "student" | "subject" | "sample" | "trial" | "id" | "participant" | "row"
                )
            });
            let looks_like_rubric = has_rubric_label || (has_weight_col && !first_is_data_id);
            if looks_like_rubric {
                let weight_col = cols_lower.iter().position(|c| {
                    c.contains("weight")
                        || c.contains("point")
                        || c.contains("pts")
                        || c.contains('%')
                });
                let desc_col = cols_lower.iter().position(|c| {
                    c.contains("desc")
                        || c.contains("expect")
                        || c.contains("detail")
                        || c.contains("excellent")
                        || c.contains("proficient")
                        || c.contains("standard")
                });
                idx = collect_rubric_rows(lines, idx + 2, weight_col, desc_col, &mut criteria);
                continue;
            }
        }
        idx += 1;
    }
    criteria
}

fn collect_rubric_rows(
    lines: &[&str],
    start: usize,
    weight_col: Option<usize>,
    desc_col: Option<usize>,
    criteria: &mut Vec<RubricCriterion>,
) -> usize {
    let mut row_idx = start;
    while row_idx < lines.len() {
        let row = lines[row_idx].trim();
        if !row.starts_with('|') {
            break;
        }
        let cells = split_table_row(row);
        if let Some(name) = cells.first()
            && !name.is_empty()
            && !name.eq_ignore_ascii_case("total")
        {
            let weight = weight_col
                .and_then(|c| cells.get(c))
                .filter(|s| !s.is_empty())
                .cloned();
            let description = desc_col
                .and_then(|c| cells.get(c))
                .cloned()
                .unwrap_or_else(|| {
                    cells
                        .iter()
                        .enumerate()
                        .filter(|&(i, _)| i != 0 && Some(i) != weight_col)
                        .map(|(_, s)| s.as_str())
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join("; ")
                });
            let id = format!("R{}", criteria.len() + 1);
            criteria.push(RubricCriterion {
                id,
                name: name.clone(),
                weight,
                description,
                status: SlotStatus::Quoted,
            });
        }
        row_idx += 1;
    }
    row_idx
}

fn parse_bulleted_rubric(lines: &[&str]) -> Vec<RubricCriterion> {
    let mut criteria = Vec::new();
    let mut in_rubric = false;
    for raw in lines {
        let trimmed = raw.trim();
        let lower = trimmed.to_ascii_lowercase();
        if trimmed.starts_with('#') || lower.ends_with("rubric:") || lower == "rubric" {
            in_rubric = lower.contains("rubric");
            continue;
        }
        if !in_rubric || trimmed.is_empty() {
            continue;
        }
        let body = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| strip_number_prefix(trimmed));
        if let Some(item) = body
            && let Some((head, desc)) = item.split_once(':')
        {
            let (name, weight) = split_name_and_weight(head.trim());
            if !name.is_empty() {
                let id = format!("R{}", criteria.len() + 1);
                criteria.push(RubricCriterion {
                    id,
                    name,
                    weight,
                    description: desc.trim().to_owned(),
                    status: SlotStatus::Quoted,
                });
            }
        }
    }
    criteria
}

fn is_markdown_separator(line: &str) -> bool {
    if !line.starts_with('|') {
        return false;
    }
    let cells = split_table_row(line);
    !cells.is_empty()
        && cells
            .iter()
            .all(|c| !c.is_empty() && c.bytes().all(|b| matches!(b, b'-' | b':' | b' ')))
}

fn split_table_row(line: &str) -> Vec<String> {
    let trimmed = line.trim().trim_start_matches('|').trim_end_matches('|');
    trimmed
        .split('|')
        .map(|cell| cell.trim().to_owned())
        .collect()
}

fn split_name_and_weight(head: &str) -> (String, Option<String>) {
    if let (Some(open), Some(close)) = (head.rfind('('), head.rfind(')'))
        && close > open
    {
        let inside = head[open + 1..close].trim();
        let name = head[..open].trim();
        if inside.chars().any(|c| c.is_ascii_digit()) {
            return (name.to_owned(), Some(inside.to_owned()));
        }
    }
    (head.to_owned(), None)
}

/// Extracts numbered tasks, problems, or explicit checklist requirements, preserving
/// indented sub-items, formulas, and multiple-choice options belonging to each task.
#[must_use]
pub fn extract_numbered_tasks(text: &str) -> Vec<RequirementTask> {
    let mut tasks: Vec<RequirementTask> = Vec::new();
    let mut in_rubric_table = false;
    let mut in_task = false;

    for raw in text.lines() {
        let trimmed = raw.trim();
        let lower = trimmed.to_ascii_lowercase();
        if trimmed.is_empty() {
            in_task = false;
            continue;
        }
        if trimmed.starts_with('#') {
            in_rubric_table = lower.contains("rubric");
            in_task = false;
            continue;
        }
        if lower == "rubric:"
            || lower == "rubric"
            || lower.starts_with("rubric ")
            || lower.starts_with("checklist rubric")
        {
            in_rubric_table = true;
            in_task = false;
            continue;
        }
        if trimmed.starts_with('|') {
            in_task = false;
            continue;
        }
        if in_rubric_table {
            // Leave rubric block once we hit another clear section.
            if lower.starts_with("tasks")
                || lower.starts_with("questions")
                || lower.starts_with("problems")
            {
                in_rubric_table = false;
            } else {
                continue;
            }
        }

        let is_indented = raw.starts_with("  ") || raw.starts_with('\t');
        if !is_indented {
            let extracted = strip_number_prefix(trimmed)
                .or_else(|| strip_problem_prefix(trimmed))
                .or_else(|| trimmed.strip_prefix("- [ ] ").map(str::trim));

            if let Some(desc) = extracted
                && !desc.is_empty()
            {
                let number = (tasks.len() + 1) as u64;
                let optional = desc.to_ascii_lowercase().starts_with("(optional)")
                    || desc.to_ascii_lowercase().starts_with("optional:");
                tasks.push(RequirementTask {
                    id: format!("T{number}"),
                    number,
                    description: desc.to_owned(),
                    required: !optional,
                    status: SlotStatus::Quoted,
                });
                in_task = true;
                continue;
            }
        }

        // Preserve indented sub-questions, formulas, excerpts, and A)/B)/C)/D) choices
        // directly on the parent task so downstream outline, build, and QA stages see them.
        if in_task
            && (is_indented || looks_like_mcq_choice_line(trimmed))
            && let Some(last) = tasks.last_mut()
            && last.description.len() + trimmed.len() < 2_400
        {
            last.description.push('\n');
            last.description.push_str(trimmed);
        } else {
            in_task = false;
        }
    }

    tasks
}

fn looks_like_mcq_choice_line(trimmed: &str) -> bool {
    let bytes = trimmed.as_bytes();
    bytes.len() >= 3
        && matches!(bytes[0], b'A'..=b'E')
        && matches!(bytes[1], b')' | b'.')
        && bytes[2] == b' '
}

fn strip_number_prefix(line: &str) -> Option<&str> {
    let digits_len = line.bytes().take_while(u8::is_ascii_digit).count();
    if digits_len == 0 || digits_len > 3 {
        return None;
    }
    let rest = &line[digits_len..];
    if let Some(after) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
        return Some(after.trim());
    }
    None
}

fn strip_problem_prefix(line: &str) -> Option<&str> {
    let lower = line.to_ascii_lowercase();
    for prefix in ["problem ", "question ", "task ", "q"] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            if digits > 0 && digits <= 3 {
                let offset = prefix.len() + digits;
                let tail = &line[offset..];
                if let Some(after) = tail
                    .strip_prefix(": ")
                    .or_else(|| tail.strip_prefix(". "))
                    .or_else(|| tail.strip_prefix(") "))
                {
                    return Some(after.trim());
                }
            }
        }
    }
    None
}

fn is_numbered_subtask_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 3 {
        return false;
    }
    let rest = &trimmed[digits..];
    rest.starts_with(". ") || rest.starts_with(") ")
}

fn length_scope_tokens(text: &str) -> Vec<String> {
    let numbered_lines = text.lines().filter(|l| is_numbered_subtask_line(l)).count();
    let scope_text = if numbered_lines >= 2 {
        text.lines()
            .filter(|l| !is_numbered_subtask_line(l))
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        text.to_owned()
    };
    fold_latin_diacritics(&scope_text.to_lowercase())
        .split_whitespace()
        .map(|t| t.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect()
}

fn is_word_length_unit(tok: &str) -> bool {
    matches!(
        tok,
        "word"
            | "words"
            | "mot"
            | "mots"
            | "palabra"
            | "palabras"
            | "wort"
            | "worter"
            | "wortern"
            | "woerter"
            | "woertern"
    )
}

/// Extracts whole-document word-count and page-count bounds when explicitly stated in the
/// assignment (English, French, Spanish, and German units and range connectors).
///
/// When an assignment contains multiple numbered subtasks (`>= 2`), length ranges scoped inside
/// an individual numbered subtask line (for example `"4. Write one short paragraph (80 to 120 words)"`)
/// are not promoted to whole-document word limits so earlier tasks are never truncated.
#[must_use]
pub fn extract_length_bounds(text: &str) -> LengthBounds {
    let mut bounds = LengthBounds::default();
    let tokens = length_scope_tokens(text);

    for (i, tok) in tokens.iter().enumerate() {
        let is_word_unit = is_word_length_unit(tok);
        let is_page_unit = matches!(
            tok.as_str(),
            "page" | "pages" | "pagina" | "paginas" | "seite" | "seiten"
        );
        if !is_word_unit && !is_page_unit {
            continue;
        }
        if i == 0 {
            continue;
        }
        // "Chapter 12, pages 40 to 55" names a place. "3 pages, 600 words" gives two lengths.
        let after = &tokens[i + 1..tokens.len().min(i + 5)];
        if is_page_unit
            && after
                .first()
                .is_some_and(|t| t.starts_with(|c: char| c.is_ascii_digit()))
            && !after.iter().any(|t| is_word_length_unit(t))
        {
            continue;
        }
        let prev = &tokens[i - 1];

        // Case 1: hyphenated range `500-750 words` or `3-5 pages`
        if let Some((a, b)) = prev.split_once('-')
            && let (Some(left), Some(right)) = (parse_count(a), parse_count(b))
        {
            let (min, max) = if left <= right {
                (left, right)
            } else {
                (right, left)
            };
            if is_word_unit {
                bounds.word_min = Some(min);
                bounds.word_max = Some(max);
            } else {
                bounds.page_min = Some(min);
                bounds.page_max = Some(max);
            }
            continue;
        }

        // Case 2: `500 to 750 words`, `between 500 and 750 words`, `250 a 350 mots`, `300 a 450 palabras`
        if i >= 3
            && matches!(
                tokens[i - 2].as_str(),
                "to" | "and" | "a" | "et" | "y" | "bis"
            )
            && let (Some(left), Some(right)) = (parse_count(&tokens[i - 3]), parse_count(prev))
        {
            let (min, max) = if left <= right {
                (left, right)
            } else {
                (right, left)
            };
            if is_word_unit {
                bounds.word_min = Some(min);
                bounds.word_max = Some(max);
            } else {
                bounds.page_min = Some(min);
                bounds.page_max = Some(max);
            }
            continue;
        }

        // Case 3: single bound `at least 500 words`, `maximum 1000 words`, `minimum 3 pages`, `800 words`
        if let Some(num) = parse_count(prev) {
            let two_back = i
                .checked_sub(2)
                .and_then(|idx| tokens.get(idx))
                .map(String::as_str);
            let three_back = i
                .checked_sub(3)
                .and_then(|idx| tokens.get(idx))
                .map(String::as_str);
            let is_min = matches!(two_back, Some("minimum" | "min" | "least"))
                || (three_back == Some("at") && two_back == Some("least"));
            let is_max = matches!(two_back, Some("maximum" | "max" | "most" | "under"))
                || (three_back == Some("at") && two_back == Some("most"))
                || (three_back == Some("up") && two_back == Some("to"));

            let (slot_min, slot_max) = if is_word_unit {
                (&mut bounds.word_min, &mut bounds.word_max)
            } else {
                (&mut bounds.page_min, &mut bounds.page_max)
            };
            apply_single_bound(slot_min, slot_max, num, is_min, is_max);
        }
    }

    if let (Some(min), Some(max)) = (bounds.word_min, bounds.word_max)
        && min > max
    {
        bounds.word_max = None;
    }
    if let (Some(min), Some(max)) = (bounds.page_min, bounds.page_max)
        && min > max
    {
        bounds.page_max = None;
    }

    bounds
}

fn apply_single_bound(
    slot_min: &mut Option<u64>,
    slot_max: &mut Option<u64>,
    num: u64,
    is_min: bool,
    is_max: bool,
) {
    if is_min {
        *slot_min = Some(slot_min.map_or(num, |prev_min| prev_min.max(num)));
        if let Some(cur_max) = *slot_max
            && cur_max < slot_min.unwrap_or(0)
        {
            *slot_max = None;
        }
    } else if is_max {
        if slot_min.is_none_or(|cur_min| num >= cur_min) {
            *slot_max = Some(num);
        }
    } else if slot_min.is_none() && slot_max.is_none() {
        *slot_min = Some(num);
        *slot_max = Some(num);
    }
}

fn parse_count(raw: &str) -> Option<u64> {
    let cleaned: String = raw.chars().filter(|&c| c != ',').collect();
    if cleaned.is_empty() || !cleaned.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value = cleaned.parse::<u64>().ok()?;
    if value == 0 { None } else { Some(value) }
}

/// Extracts an explicitly labeled due date line if present (English, French, Spanish, Japanese).
#[must_use]
pub fn extract_due_date(text: &str) -> Option<String> {
    const PREFIXES: &[&str] = &[
        "due date:",
        "due:",
        "submit by:",
        "deadline:",
        "date limite:",
        "a rendre le:",
        "fecha limite:",
        "entrega:",
        "提出期限:",
        "提出期限：",
        "締切:",
        "締切：",
    ];
    for line in text.lines() {
        if let Some(value) = strip_multilingual_label_prefix(line, PREFIXES)
            && !is_blank_placeholder(&value)
        {
            return Some(value);
        }
    }
    None
}

/// Extracts explicitly labeled course and unit lines if present (English, French, Spanish, Japanese).
#[must_use]
pub fn extract_course_and_unit(text: &str) -> (Option<String>, Option<String>) {
    const COURSE_PREFIXES: &[&str] = &[
        "course:",
        "class:",
        "subject:",
        "cours:",
        "matiere:",
        "curso:",
        "asignatura:",
        "科目:",
        "科目：",
        "授業:",
        "授業：",
    ];
    const UNIT_PREFIXES: &[&str] = &[
        "unit:",
        "module:",
        "chapter:",
        "topic:",
        "chapitre:",
        "theme:",
        "tema:",
        "unidad:",
        "単元:",
        "単元：",
    ];
    let mut course = None;
    let mut unit = None;
    for line in text.lines() {
        if course.is_none()
            && let Some(val) = strip_multilingual_label_prefix(line, COURSE_PREFIXES)
            && !is_blank_placeholder(&val)
        {
            course = Some(val);
        }
        if unit.is_none()
            && let Some(val) = strip_multilingual_label_prefix(line, UNIT_PREFIXES)
            && !is_blank_placeholder(&val)
        {
            unit = Some(val);
        }
    }
    (course, unit)
}

fn strip_multilingual_label_prefix(line: &str, prefixes: &[&str]) -> Option<String> {
    let trimmed = line.trim();
    if let Some((head, tail)) = trimmed
        .split_once(':')
        .or_else(|| trimmed.split_once('\u{FF1A}'))
    {
        let head_folded = format!("{}:", fold_latin_diacritics(head.trim()));
        let head_exact = format!("{}:", head.trim());
        let head_fw = format!("{}\u{FF1A}", head.trim());
        if prefixes
            .iter()
            .any(|p| *p == head_folded || *p == head_exact || *p == head_fw)
        {
            let val = tail.trim();
            if !val.is_empty() {
                return Some(val.to_owned());
            }
        }
    }
    None
}

fn is_blank_placeholder(val: &str) -> bool {
    val.chars().all(|c| matches!(c, '_' | '-' | '.' | ' '))
}

/// Extracts an explicitly stated grade or education level from the assignment text, if any.
///
/// Explicit prefixed headers (`Level:`, `Grade:`, `Grade Level:`, `Expected Level:`,
/// French `Niveau:`, Spanish `Nivel:`, Japanese `学年:`/`レベル:`) preserve
/// the assignment's exact wording via [`EducationLevel::parse`] unless left blank.
#[must_use]
pub fn extract_expected_level(text: &str) -> Option<EducationLevel> {
    const LEVEL_PREFIXES: &[&str] = &[
        "level:",
        "grade:",
        "grade level:",
        "expected level:",
        "niveau:",
        "nivel:",
        "学年:",
        "学年：",
        "レベル:",
        "レベル：",
    ];
    for line in text.lines() {
        if let Some(val) = strip_multilingual_label_prefix(line, LEVEL_PREFIXES)
            && !is_blank_placeholder(&val)
            && let Ok(lvl) = EducationLevel::parse(&val)
            && !lvl.is_unspecified()
        {
            return Some(lvl);
        }
    }

    let lower = text.to_ascii_lowercase();
    for (needle, grade) in [
        ("1st grade", 1),
        ("first grade", 1),
        ("2nd grade", 2),
        ("second grade", 2),
        ("3rd grade", 3),
        ("third grade", 3),
        ("4th grade", 4),
        ("fourth grade", 4),
        ("5th grade", 5),
        ("fifth grade", 5),
        ("6th grade", 6),
        ("sixth grade", 6),
        ("7th grade", 7),
        ("seventh grade", 7),
        ("8th grade", 8),
        ("eighth grade", 8),
        ("9th grade", 9),
        ("ninth grade", 9),
        ("10th grade", 10),
        ("tenth grade", 10),
        ("11th grade", 11),
        ("eleventh grade", 11),
        ("12th grade", 12),
        ("twelfth grade", 12),
    ] {
        if lower.contains(needle) {
            return Some(EducationLevel::Grade(grade));
        }
    }
    if lower.contains("undergraduate") {
        return Some(EducationLevel::Undergraduate);
    }
    if lower.contains("phd") || lower.contains("doctoral") {
        return Some(EducationLevel::Phd);
    }
    None
}

/// Detects `fill`, `compose`, or `both` strictly from explicit cues in the assignment text.
///
/// Returns `None` when the text lacks clear cues so intake asks instead of guessing.
#[must_use]
pub fn detect_output_mode(text: &str) -> Option<OutputMode> {
    let lower = text.to_ascii_lowercase();

    // Underscore blanks on header lines (`Name: _____  Date: _____`) are header slots, not worksheet blanks.
    let has_non_header_blanks = text.lines().any(|line| {
        let l = line.trim().to_ascii_lowercase();
        let is_header_slot = l.starts_with("name:")
            || l.starts_with("student:")
            || l.starts_with("date:")
            || l.starts_with("course:")
            || l.starts_with("class:")
            || l.starts_with("instructor:")
            || l.starts_with("teacher:");
        !is_header_slot && line.contains("____")
    });

    let folded = fold_latin_diacritics(&lower);
    let fill_cues = lower.contains("worksheet")
        || lower.contains("fill in the blank")
        || lower.contains("fill-in-the-blank")
        || lower.contains("fill out the form")
        || lower.contains("complete the worksheet")
        || lower.contains("complete the table")
        || lower.contains("show your work on this sheet")
        || has_non_header_blanks
        || lower.contains("answer: _")
        || folded.contains("multiple choice")
        || folded.contains("qcm")
        || folded.contains("choix multiple")
        || folded.contains("opcion multiple")
        || folded.contains("auswahlaufgabe")
        || text.contains("選択問題")
        || text.contains("객관식");

    let compose_cues = folded.contains("write an essay")
        || folded.contains("write a paper")
        || folded.contains("write a report")
        || folded.contains("write a concise")
        || folded.contains("write a paragraph")
        || folded.contains("write one short paragraph")
        || folded.contains("prove algebraically")
        || folded.contains("geometric proof")
        || folded.contains("word report")
        || folded.contains("word essay")
        || folded.contains("word book report")
        || folded.contains("word document-based")
        || folded.contains("word policy brief")
        || folded.contains("word methodological critique")
        || folded.contains("compose an essay")
        || folded.contains("compose a")
        || folded.contains("analytical essay")
        || folded.contains("argumentative essay")
        || folded.contains("persuasive essay")
        || folded.contains("research paper")
        || folded.contains("book report")
        || folded.contains("literature review")
        || folded.contains("lab report")
        || folded.contains("compte rendu")
        || folded.contains("critique methodologique")
        || folded.contains("redigez une critique")
        || folded.contains("redigez un compte rendu")
        || folded.contains("revision critica")
        || folded.contains("redacte una revision")
        || folded.contains("redacte un ensayo")
        || folded.contains("ensayo analitico")
        || folded.contains("problem set")
        || folded.contains("white paper")
        || folded.contains("policy brief")
        || folded.contains("methodological critique")
        || folded.contains("thesis statement")
        || folded.contains("essai argument")
        || folded.contains("redigez un essai")
        || folded.contains("devoir de")
        || folded.contains("demontrer par recurrence")
        || folded.contains("informe analitico")
        || folded.contains("escriba un ensayo")
        || folded.contains("tarea de")
        || (folded.contains("demuestra") && folded.contains("teorema"))
        || folded.contains("aufgabenblatt")
        || folded.contains("quellenkritik")
        || text.contains("小論文")
        || text.contains("作文")
        || text.contains("演習課題")
        || text.contains("証明問題")
        || text.contains("증명 문제")
        || (folded.contains("essay") && (folded.contains("words") || folded.contains("pages")))
        || (folded.contains("compare") && folded.contains("markdown table"));

    match (fill_cues, compose_cues) {
        (true, true) => Some(OutputMode::Both),
        (true, false) => Some(OutputMode::Fill),
        (false, true) => Some(OutputMode::Compose),
        (false, false) => None,
    }
}

pub(crate) fn fold_latin_diacritics(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

/// Estimates syllable count for an English/Latin word token (heuristic for readability indices).
#[must_use]
pub fn estimate_syllables_en(word: &str) -> usize {
    let letters: Vec<char> = word
        .chars()
        .filter(char::is_ascii_alphabetic)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if letters.is_empty() {
        return 0;
    }
    let is_vowel = |c: char| matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y');
    let mut clusters = 0usize;
    let mut prev_vowel = false;
    for &ch in &letters {
        let v = is_vowel(ch);
        if v && !prev_vowel {
            clusters += 1;
        }
        prev_vowel = v;
    }
    let len = letters.len();
    let ends_silent_e = len > 2
        && letters[len - 1] == 'e'
        && !(letters[len - 2] == 'l' && len >= 3 && !is_vowel(letters[len - 3]));
    if ends_silent_e && clusters > 1 {
        clusters -= 1;
    }
    clusters.max(1)
}

/// Psycholinguistic readability and length-invariant lexical-diversity profile (`MATTR-50`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReadabilityMetrics {
    /// Total word tokens analyzed.
    pub words: usize,
    /// Detected sentence count (`>= 1` when `words > 0`).
    pub sentences: usize,
    /// Mean sentence length in words.
    pub mean_sentence_words: f64,
    /// Mean alphanumeric character length per word.
    pub mean_word_chars: f64,
    /// Flesch-Kincaid Grade Level (`0.39 * ASL + 11.8 * ASW - 15.59`).
    pub flesch_kincaid_grade: f64,
    /// Automated Readability Index (`4.71 * CPW + 0.5 * ASL - 21.43`).
    pub automated_readability_index: f64,
    /// Length-invariant Moving-Average Type-Token Ratio (`window = 50` tokens).
    pub mattr_50: f64,
}

/// Computes Flesch-Kincaid Grade Level, Automated Readability Index, and exact `MATTR-50`.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn compute_readability_metrics(text: &str) -> ReadabilityMetrics {
    let mut words = Vec::new();
    let mut total_chars = 0usize;
    let mut total_syllables = 0usize;
    let mut sentences = 0usize;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with("---")
            || trimmed.starts_with('|')
        {
            continue;
        }
        let mut saw_line_word = false;
        let mut ended_sentence = false;
        for raw in trimmed.split_whitespace() {
            let core = raw.trim_matches(|c: char| !c.is_alphanumeric());
            if core.is_empty() {
                continue;
            }
            saw_line_word = true;
            words.push(core.to_lowercase());
            total_chars += core.chars().count();
            total_syllables += estimate_syllables_en(core).max(1);
            if raw
                .trim_end_matches(['"', '\'', ')', ']'])
                .ends_with(['.', '!', '?'])
            {
                sentences += 1;
                ended_sentence = true;
            } else {
                ended_sentence = false;
            }
        }
        if saw_line_word && !ended_sentence {
            sentences += 1;
        }
    }

    let word_count = words.len();
    if word_count == 0 {
        return ReadabilityMetrics {
            words: 0,
            sentences: 0,
            mean_sentence_words: 0.0,
            mean_word_chars: 0.0,
            flesch_kincaid_grade: 0.0,
            automated_readability_index: 0.0,
            mattr_50: 0.0,
        };
    }

    let sent_count = sentences.max(1);
    let asl = word_count as f64 / sent_count as f64;
    let asw = total_syllables as f64 / word_count as f64;
    let cpw = total_chars as f64 / word_count as f64;
    let fkgl = (0.39 * asl + 11.8 * asw - 15.59).max(0.0);
    let ari = (4.71 * cpw + 0.5 * asl - 21.43).max(0.0);
    let mattr_50 = compute_mattr_window(&words, 50);

    ReadabilityMetrics {
        words: word_count,
        sentences: sent_count,
        mean_sentence_words: asl,
        mean_word_chars: cpw,
        flesch_kincaid_grade: fkgl,
        automated_readability_index: ari,
        mattr_50,
    }
}

#[allow(clippy::cast_precision_loss)]
fn compute_mattr_window(tokens: &[String], window: usize) -> f64 {
    if tokens.is_empty() {
        return 0.0;
    }
    let mut freq = std::collections::HashMap::<&str, usize>::new();
    if tokens.len() <= window {
        for tok in tokens {
            *freq.entry(tok.as_str()).or_insert(0) += 1;
        }
        return freq.len() as f64 / tokens.len() as f64;
    }

    for tok in &tokens[..window] {
        *freq.entry(tok.as_str()).or_insert(0) += 1;
    }
    let mut sum_ttr = freq.len() as f64 / window as f64;
    let windows = tokens.len() - window + 1;
    for idx in 1..windows {
        let outgoing = tokens[idx - 1].as_str();
        if let Some(count) = freq.get_mut(outgoing) {
            if *count <= 1 {
                freq.remove(outgoing);
            } else {
                *count -= 1;
            }
        }
        let incoming = tokens[idx + window - 1].as_str();
        *freq.entry(incoming).or_insert(0) += 1;
        sum_ttr += freq.len() as f64 / window as f64;
    }
    sum_ttr / windows as f64
}

/// Produces an advisory readability/lexical calibration note for Latin-script drafts (`>= 40` words).
///
/// Calibration hints guide level plausibility checks only and are never treated as grades or detectors.
#[must_use]
pub fn assess_level_readability_calibration(text: &str, level: &EducationLevel) -> String {
    let alpha_total = text.chars().filter(|c| c.is_alphabetic()).count();
    let ascii_alpha = text.chars().filter(char::is_ascii_alphabetic).count();
    if alpha_total == 0 || ascii_alpha.saturating_mul(2) < alpha_total {
        return String::new();
    }
    let m = compute_readability_metrics(text);
    if m.words < 40 {
        return String::new();
    }

    let range = match level {
        EducationLevel::Grade(0..=3) => Some((0.0, 6.0)),
        EducationLevel::Grade(4..=8) => Some((3.5, 10.5)),
        EducationLevel::Grade(_) => Some((7.5, 14.5)),
        EducationLevel::Undergraduate => Some((10.0, 17.0)),
        EducationLevel::Masters | EducationLevel::Phd => Some((11.5, 22.0)),
        EducationLevel::Professional(_)
        | EducationLevel::Custom(_)
        | EducationLevel::Unspecified => None,
    };
    let status = range.map_or("neutral", |(lo, hi)| {
        if m.flesch_kincaid_grade < lo {
            "below target readability range"
        } else if m.flesch_kincaid_grade > hi {
            "above target readability range"
        } else {
            "within target readability range"
        }
    });
    format!(
        "Readability check (FKGL={:.1}, ARI={:.1}, MATTR-50={:.2}; {status} - calibration hint only, never a grade)",
        m.flesch_kincaid_grade, m.automated_readability_index, m.mattr_50
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_words_chars_and_pages() {
        assert_eq!(count_words("Hello, world! 2026 -- test."), 4);
        assert_eq!(count_words("   \n\t "), 0);
        assert_eq!(count_chars_no_space("a b\nc"), 3);
        assert_eq!(estimate_pages_ceil(0, 250), 0);
        assert_eq!(estimate_pages_ceil(250, 250), 1);
        assert_eq!(estimate_pages_ceil(251, 250), 2);
        assert!((estimate_pages(500, 250) - 2.0).abs() < f64::EPSILON);
    }

    #[test]
    fn extracts_markdown_and_setext_headings() {
        let doc = "# Main Title\n\nIntro\n\n## Methods\n\n```\n# Not a heading\n```\n\nDiscussion\n----------\n";
        let headings = extract_headings(doc);
        assert_eq!(headings.len(), 3);
        assert_eq!(headings[0].level, 1);
        assert_eq!(headings[0].text, "Main Title");
        assert_eq!(headings[1].level, 2);
        assert_eq!(headings[1].text, "Methods");
        assert_eq!(headings[2].level, 2);
        assert_eq!(headings[2].text, "Discussion");
    }

    #[test]
    fn detects_citation_styles_and_header_slots() {
        assert_eq!(
            detect_citation_styles("Format using MLA 9th edition."),
            vec![CitationStyle::Mla]
        );
        assert_eq!(
            detect_citation_styles("Prior work shows this (Rivera, 2024)."),
            vec![CitationStyle::Apa]
        );
        assert_eq!(
            detect_citation_styles("See reference [12] for details."),
            vec![CitationStyle::Ieee]
        );

        let slots = detect_header_slots(
            "Include an MLA header with your name and date.\nName: ____\nDate: ____",
        );
        assert!(slots.has_header_block);
        assert!(slots.has_name_slot);
        assert!(slots.has_date_slot);
        assert_eq!(slots.detected_date_format.as_deref(), Some("D Month YYYY"));
    }

    #[test]
    fn parses_rubric_tables_tasks_and_lengths() {
        let doc = "\
# Essay Prompt
Write an analytical essay of 800-1,000 words.
Due date: December 15, 2026

1. State a clear thesis.
2. Cite at least three primary sources.

| Criterion | Weight | Description |
| --- | --- | --- |
| Thesis | 30% | Clear, arguable claim |
| Evidence | 40% | Primary source citations |
";
        let rubric = parse_rubric_table(doc);
        assert_eq!(rubric.len(), 2);
        assert_eq!(rubric[0].name, "Thesis");
        assert_eq!(rubric[0].weight.as_deref(), Some("30%"));

        let tasks = extract_numbered_tasks(doc);
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].id, "T1");

        let bounds = extract_length_bounds(doc);
        assert_eq!(bounds.word_min, Some(800));
        assert_eq!(bounds.word_max, Some(1000));
        assert_eq!(extract_due_date(doc).as_deref(), Some("December 15, 2026"));
        assert_eq!(detect_output_mode(doc), Some(OutputMode::Compose));
    }
}
