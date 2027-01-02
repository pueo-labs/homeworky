//! Structured Markdown parser turning `homeworky` Markdown documents into native Slint
//! [`MdBlock`] models with inline [`slint::StyledText`] formatting and interactive disclosures.

use std::collections::HashSet;
use std::hash::BuildHasher;

use homeworky::math::{MathDocument, Piece};
use slint::{ModelRc, SharedString, StyledText, VecModel};

use crate::MdBlock;

/// Block kind discriminants matching `ui/markdown.slint`.
pub const KIND_H1: i32 = 0;
/// Heading level 2.
pub const KIND_H2: i32 = 1;
/// Heading level 3.
pub const KIND_H3: i32 = 2;
/// Body paragraph with inline styled Markdown.
pub const KIND_PARAGRAPH: i32 = 3;
/// Unordered list item.
pub const KIND_BULLET: i32 = 4;
/// Ordered list item.
pub const KIND_ORDERED: i32 = 5;
/// Blockquote.
pub const KIND_QUOTE: i32 = 6;
/// Fenced monospace code block.
pub const KIND_CODE: i32 = 7;
/// Horizontal rule divider.
pub const KIND_DIVIDER: i32 = 8;
/// Subtle italic notice line.
pub const KIND_NOTICE: i32 = 9;
/// Academic paper header metadata card (`Name:`, `Course:`, `Date:`).
pub const KIND_HEADER_META: i32 = 10;
/// Interactive disclosure (`<details><summary>...</summary>...</details>`).
pub const KIND_DISCLOSURE: i32 = 11;
/// Markdown table header row.
pub const KIND_TABLE_HEADER: i32 = 12;
/// Markdown table body row.
pub const KIND_TABLE_ROW: i32 = 13;

/// Parses Markdown text into a list of [`MdBlock`] items for [`MarkdownView`].
///
/// `expanded_disclosures` holds the `0`-based indices of `<details>` disclosures currently open.
#[must_use]
pub fn parse_markdown_blocks<S: BuildHasher>(
    md: &str,
    expanded_disclosures: &HashSet<i32, S>,
) -> Vec<MdBlock> {
    let doc = MathDocument::parse(md);
    let lines: Vec<&str> = doc.text.lines().collect();
    let mut blocks = Vec::new();
    let mut idx = 0;
    let mut disclosure_seq: i32 = 0;

    while idx < lines.len() {
        let raw_line = lines[idx];
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            idx += 1;
            continue;
        }

        if let Some(next_idx) = try_parse_code_fence(&lines, idx, &mut blocks) {
            idx = next_idx;
            continue;
        }
        if let Some(span) = doc.display_line(trimmed) {
            // One block for each step, so aligned work stays on separate lines.
            for step in span.unicode_lines() {
                blocks.push(make_math_block(&step));
            }
            idx += 1;
            continue;
        }
        if let Some(next_idx) = try_parse_header_meta(&lines, idx, &mut blocks, &doc) {
            idx = next_idx;
            continue;
        }
        if let Some(next_idx) = try_parse_disclosure(
            &lines,
            idx,
            &mut disclosure_seq,
            expanded_disclosures,
            &mut blocks,
            &doc,
        ) {
            idx = next_idx;
            continue;
        }
        if let Some(next_idx) = try_parse_table(&lines, idx, &mut blocks, &doc) {
            idx = next_idx;
            continue;
        }
        if let Some(next_idx) =
            try_parse_single_line_block(raw_line, trimmed, idx, &mut blocks, &doc)
        {
            idx = next_idx;
            continue;
        }

        // Accumulate contiguous paragraph lines until a block boundary.
        let (para, next_idx) = collect_paragraph(&lines, idx, &doc);
        blocks.push(make_styled_block(KIND_PARAGRAPH, &para, "", 0, &doc));
        idx = next_idx;
    }

    blocks
}

fn empty_block(kind: i32) -> MdBlock {
    MdBlock {
        kind,
        plain: SharedString::default(),
        styled: StyledText::default(),
        prefix: SharedString::default(),
        indent: 0,
        expanded: false,
        disclosure_id: -1,
        col1: SharedString::default(),
        col2: SharedString::default(),
        col3: SharedString::default(),
        cells: ModelRc::default(),
    }
}

fn make_plain_block(kind: i32, text: &str) -> MdBlock {
    let mut b = empty_block(kind);
    b.plain = SharedString::from(text);
    b
}

/// Plain block with its formulas as readable text.
fn make_text_block(kind: i32, text: &str, doc: &MathDocument) -> MdBlock {
    make_plain_block(kind, &plain_math(text, doc))
}

fn make_math_block(text: &str) -> MdBlock {
    let mut b = make_plain_block(KIND_PARAGRAPH, text);
    b.styled = StyledText::from_plain_text(text);
    b
}

fn make_styled_block(
    kind: i32,
    inline_md: &str,
    prefix: &str,
    indent: i32,
    doc: &MathDocument,
) -> MdBlock {
    let mut b = empty_block(kind);
    b.plain = SharedString::from(plain_math(inline_md, doc));
    b.styled = parse_inline_with_math(inline_md, doc);
    b.prefix = SharedString::from(prefix);
    b.indent = indent;
    b
}

/// Converts inline Markdown (`**bold**`, `*italic*`, `` `code` ``, links) into [`StyledText`],
/// falling back gracefully to plain text if any unsupported syntax appears.
#[must_use]
pub fn parse_inline_styled(raw: &str) -> StyledText {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return StyledText::default();
    }
    StyledText::from_markdown(trimmed).unwrap_or_else(|_| StyledText::from_plain_text(trimmed))
}

fn plain_math(text: &str, doc: &MathDocument) -> String {
    doc.render(text, |span| span.unicode_lines().join("\n"))
}

/// Styles inline Markdown around formulas. Formula text is escaped first, so `a < b` or `a_b`
/// in a formula is never read as HTML or emphasis.
fn parse_inline_with_math(raw: &str, doc: &MathDocument) -> StyledText {
    let has_math = doc
        .pieces(raw)
        .iter()
        .any(|piece| matches!(piece, Piece::Math(_)));
    if !has_math {
        return parse_inline_styled(raw);
    }
    let escaped = doc.render(raw.trim(), |span| {
        span.unicode_lines()
            .iter()
            .map(|line| escape_markdown(line))
            .collect::<Vec<_>>()
            .join("\\\n")
    });
    StyledText::from_markdown(&escaped)
        .unwrap_or_else(|_| StyledText::from_plain_text(&plain_math(raw.trim(), doc)))
}

fn escape_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for c in text.chars() {
        if c.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn try_parse_code_fence(lines: &[&str], start: usize, out: &mut Vec<MdBlock>) -> Option<usize> {
    let trimmed = lines[start].trim_start();
    if !trimmed.starts_with("```") {
        return None;
    }
    let mut code = Vec::new();
    let mut i = start + 1;
    while i < lines.len() {
        if lines[i].trim_start().starts_with("```") {
            i += 1;
            break;
        }
        code.push(lines[i]);
        i += 1;
    }
    out.push(make_plain_block(KIND_CODE, &code.join("\n")));
    Some(i)
}

fn is_header_meta_line(trimmed: &str) -> bool {
    const KEYS: [&str; 6] = [
        "Name:",
        "Course:",
        "Date:",
        "Instructor:",
        "Class:",
        "Period:",
    ];
    KEYS.iter().any(|k| trimmed.starts_with(k))
}

fn try_parse_header_meta(
    lines: &[&str],
    start: usize,
    out: &mut Vec<MdBlock>,
    doc: &MathDocument,
) -> Option<usize> {
    if !is_header_meta_line(lines[start].trim()) {
        return None;
    }
    let mut meta_lines = Vec::new();
    let mut i = start;
    while i < lines.len() {
        let t = lines[i].trim();
        if t.is_empty() || !is_header_meta_line(t) {
            break;
        }
        meta_lines.push(t);
        i += 1;
    }
    if meta_lines.len() >= 2 {
        out.push(make_text_block(
            KIND_HEADER_META,
            &meta_lines.join("\n"),
            doc,
        ));
        Some(i)
    } else {
        None
    }
}

fn try_parse_disclosure<S: BuildHasher>(
    lines: &[&str],
    start: usize,
    disclosure_seq: &mut i32,
    expanded: &HashSet<i32, S>,
    out: &mut Vec<MdBlock>,
    doc: &MathDocument,
) -> Option<usize> {
    let trimmed = lines[start].trim();
    if !trimmed.contains("<details>") {
        return None;
    }
    let mut combined = String::from(trimmed);
    let mut i = start + 1;
    while !combined.contains("</details>") && i < lines.len() {
        combined.push('\n');
        combined.push_str(lines[i].trim());
        i += 1;
    }
    let after_open = combined.split_once("<details>")?.1;
    let inside = after_open
        .split_once("</details>")
        .map_or(after_open, |(body, _)| body);
    let (summary, answer) = if let Some(after_sum) = inside.split_once("<summary>") {
        if let Some((sum_text, rest)) = after_sum.1.split_once("</summary>") {
            (sum_text.trim(), rest.trim())
        } else {
            ("Show answer", inside.trim())
        }
    } else {
        ("Show answer", inside.trim())
    };

    let id = *disclosure_seq;
    *disclosure_seq += 1;
    let mut block = empty_block(KIND_DISCLOSURE);
    block.prefix = SharedString::from(if summary.is_empty() {
        "Show answer".to_owned()
    } else {
        plain_math(summary, doc)
    });
    block.plain = SharedString::from(plain_math(answer, doc));
    block.styled = parse_inline_with_math(answer, doc);
    block.disclosure_id = id;
    block.expanded = expanded.contains(&id);
    out.push(block);
    Some(i)
}

fn is_table_line(trimmed: &str) -> bool {
    trimmed.starts_with('|') && trimmed.ends_with('|') && trimmed.matches('|').count() >= 2
}

fn is_table_separator(trimmed: &str) -> bool {
    let cells = split_table_cells(trimmed);
    !cells.is_empty()
        && cells
            .iter()
            .all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')))
}

fn split_table_cells(trimmed: &str) -> Vec<String> {
    trimmed
        .trim_matches('|')
        .split('|')
        .map(|s| s.trim().to_owned())
        .collect()
}

fn make_table_block(kind: i32, cells: &[String], doc: &MathDocument) -> MdBlock {
    let mut b = empty_block(kind);
    let cleaned: Vec<SharedString> = cells
        .iter()
        .map(|c| SharedString::from(plain_math(&c.replace("**", "").replace('`', ""), doc)))
        .collect();
    b.col1 = cleaned.first().cloned().unwrap_or_default();
    b.col2 = cleaned.get(1).cloned().unwrap_or_default();
    b.col3 = cleaned.get(2).cloned().unwrap_or_default();
    b.cells = ModelRc::new(VecModel::from(cleaned));
    b
}

fn try_parse_table(
    lines: &[&str],
    start: usize,
    out: &mut Vec<MdBlock>,
    doc: &MathDocument,
) -> Option<usize> {
    if !is_table_line(lines[start].trim()) {
        return None;
    }
    let mut i = start;
    let mut saw_header = false;
    while i < lines.len() {
        let t = lines[i].trim();
        if !is_table_line(t) {
            break;
        }
        if is_table_separator(t) {
            i += 1;
            continue;
        }
        let cells = split_table_cells(t);
        if saw_header {
            out.push(make_table_block(KIND_TABLE_ROW, &cells, doc));
        } else {
            out.push(make_table_block(KIND_TABLE_HEADER, &cells, doc));
            saw_header = true;
        }
        i += 1;
    }
    Some(i)
}

fn try_parse_single_line_block(
    raw_line: &str,
    trimmed: &str,
    idx: usize,
    out: &mut Vec<MdBlock>,
    doc: &MathDocument,
) -> Option<usize> {
    if is_divider(trimmed) {
        out.push(empty_block(KIND_DIVIDER));
        return Some(idx + 1);
    }
    if let Some(heading) = trimmed.strip_prefix("# ") {
        out.push(make_text_block(KIND_H1, strip_heading_marks(heading), doc));
        return Some(idx + 1);
    }
    if let Some(heading) = trimmed.strip_prefix("## ") {
        out.push(make_text_block(KIND_H2, strip_heading_marks(heading), doc));
        return Some(idx + 1);
    }
    if let Some(heading) = trimmed
        .strip_prefix("### ")
        .or_else(|| trimmed.strip_prefix("#### "))
    {
        out.push(make_text_block(KIND_H3, strip_heading_marks(heading), doc));
        return Some(idx + 1);
    }
    if let Some(quote) = trimmed.strip_prefix('>') {
        out.push(make_styled_block(KIND_QUOTE, quote.trim(), "", 0, doc));
        return Some(idx + 1);
    }
    if is_italic_notice(trimmed) {
        let body = trimmed.trim_matches('_').trim_matches('*').trim();
        out.push(make_text_block(KIND_NOTICE, body, doc));
        return Some(idx + 1);
    }

    let indent = i32::from(leading_spaces(raw_line) >= 2);
    if let Some(item) = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
    {
        out.push(make_styled_block(KIND_BULLET, item.trim(), "", indent, doc));
        return Some(idx + 1);
    }
    if let Some((prefix, body)) = parse_ordered_item(trimmed) {
        out.push(make_styled_block(KIND_ORDERED, body, prefix, indent, doc));
        return Some(idx + 1);
    }

    None
}

fn is_divider(trimmed: &str) -> bool {
    let clean: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    clean.len() >= 3
        && (clean.chars().all(|c| c == '-')
            || clean.chars().all(|c| c == '*')
            || clean.chars().all(|c| c == '_'))
}

fn is_italic_notice(trimmed: &str) -> bool {
    trimmed.len() > 4
        && trimmed.starts_with('_')
        && trimmed.ends_with('_')
        && !trimmed.starts_with("__")
        && trimmed[1..trimmed.len() - 1].chars().all(|c| c != '_')
}

fn strip_heading_marks(s: &str) -> &str {
    s.trim().trim_end_matches('#').trim()
}

fn leading_spaces(raw: &str) -> usize {
    raw.chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .map(|c| if c == '\t' { 2 } else { 1 })
        .sum()
}

fn parse_ordered_item(trimmed: &str) -> Option<(&str, &str)> {
    let dot_pos = trimmed.find(". ")?;
    if dot_pos == 0 || dot_pos > 4 {
        return None;
    }
    let digits = &trimmed[..dot_pos];
    if !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let prefix = &trimmed[..=dot_pos];
    let body = trimmed[dot_pos + 2..].trim();
    Some((prefix, body))
}

fn is_block_start(trimmed: &str) -> bool {
    trimmed.is_empty()
        || trimmed.starts_with('#')
        || trimmed.starts_with("```")
        || trimmed.starts_with('>')
        || trimmed.starts_with("- ")
        || trimmed.starts_with("* ")
        || trimmed.contains("<details>")
        || is_divider(trimmed)
        || is_table_line(trimmed)
        || is_italic_notice(trimmed)
        || parse_ordered_item(trimmed).is_some()
}

fn collect_paragraph(lines: &[&str], start: usize, doc: &MathDocument) -> (String, usize) {
    let mut parts = vec![lines[start].trim()];
    let mut i = start + 1;
    while i < lines.len() {
        let t = lines[i].trim();
        if is_block_start(t) || is_header_meta_line(t) || doc.display_line(t).is_some() {
            break;
        }
        parts.push(t);
        i += 1;
    }
    (parts.join(" "), i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::Model as _;

    #[test]
    fn parses_deliverable_markdown_with_header_headings_lists_and_notice() {
        let md = "\
Name: Alex Rivera
Course: Environmental Science 201
Date: December 7, 2026

# Urban Green Roofs Essay

## Stormwater Runoff Reduction

Urban green roofs cut **peak runoff** by *45 percent* (`[S1]`).

- Captures early storm surge
  - Lowers combined sewer overflow
1. Compare lifecycle cost
2. Cite local data

> Municipal retention targets improve across dense corridors.

| Criterion | Weight |
| --- | --- |
| Evidence | 50% |

---

_Draft to consider. Review and edit in your own words before submitting._
";
        let blocks = parse_markdown_blocks(md, &HashSet::new());
        let kinds: Vec<i32> = blocks.iter().map(|b| b.kind).collect();
        assert_eq!(
            kinds,
            vec![
                KIND_HEADER_META,
                KIND_H1,
                KIND_H2,
                KIND_PARAGRAPH,
                KIND_BULLET,
                KIND_BULLET,
                KIND_ORDERED,
                KIND_ORDERED,
                KIND_QUOTE,
                KIND_TABLE_HEADER,
                KIND_TABLE_ROW,
                KIND_DIVIDER,
                KIND_NOTICE,
            ]
        );
        assert_eq!(blocks[1].plain.as_str(), "Urban Green Roofs Essay");
        assert_eq!(blocks[4].indent, 0);
        assert_eq!(blocks[5].indent, 1);
        assert_eq!(blocks[6].prefix.as_str(), "1.");
        assert_eq!(blocks[9].col1.as_str(), "Criterion");
        assert_eq!(blocks[10].col2.as_str(), "50%");
    }

    #[test]
    fn parses_inline_disclosures_and_respects_expanded_state() {
        let md = "\
### 15 minutes

Check question: Why do green roofs reduce urban runoff?
<details><summary>Show answer</summary>Substrate layers absorb rainfall and slow peak drainage [S1].</details>
";
        let collapsed = parse_markdown_blocks(md, &HashSet::new());
        let disc = collapsed
            .iter()
            .find(|b| b.kind == KIND_DISCLOSURE)
            .expect("disclosure block");
        assert_eq!(disc.prefix.as_str(), "Show answer");
        assert!(!disc.expanded);
        assert_eq!(disc.disclosure_id, 0);

        let mut open = HashSet::new();
        open.insert(0);
        let expanded = parse_markdown_blocks(md, &open);
        let disc_open = expanded
            .iter()
            .find(|b| b.kind == KIND_DISCLOSURE)
            .expect("disclosure block");
        assert!(disc_open.expanded);
        assert!(disc_open.plain.contains("Substrate layers"));
    }

    #[test]
    fn inline_parser_never_panics_on_unusual_html_or_braces() {
        let weird = parse_inline_styled("Keep {braces} and <unclosed tags safely [S1].");
        assert_ne!(format!("{weird:?}"), "");
    }

    #[test]
    fn formulas_become_readable_in_every_block() {
        let md = "\
# Area is $x^2$

Then ($HCl$) and **$\\frac{a+b}{c}$** with $a < b$ and $x_b * 2$.
$$
\\begin{aligned}
y &= 2(3) \\\\
&= 6
\\end{aligned}
$$
- Cost is $5 and $10

| Side | $|x|$ |
| --- | --- |
| $x_1$ | $5 |

Uses $\\weird{x}*2$ here.
<details><summary>Show answer</summary>It is $x^{10}$.</details>

```
$x^2$
```
";
        let blocks = parse_markdown_blocks(md, &HashSet::new());
        let plain: Vec<&str> = blocks.iter().map(|b| b.plain.as_str()).collect();
        assert_eq!(
            plain,
            [
                "Area is x²",
                "Then (HCl) and **(a + b)/c** with a < b and x_b ∗ 2.",
                "y = 2(3)",
                "= 6",
                "Cost is $5 and $10",
                "",
                "",
                "Uses $\\weird{x}*2$ here.",
                "It is x¹⁰.",
                "$x^2$",
            ]
        );
        assert_eq!(blocks[5].cells.row_count(), 2);
        assert_eq!(blocks[5].col2.as_str(), "|x|");
        assert_eq!(blocks[6].col1.as_str(), "x₁");
        assert_eq!(blocks[6].col2.as_str(), "$5");
    }

    #[test]
    fn formula_text_is_never_read_as_markup() {
        let doc = MathDocument::parse(r"**Given** $a < b$, $x_b * y_b * 2$ and $\weird{x}*2*$");
        let styled = format!("{:?}", parse_inline_with_math(&doc.text, &doc));
        // The styled parser accepted the line, so bold still works, and no mark was eaten.
        assert!(styled.contains("Strong"), "{styled}");
        assert!(
            styled.contains("Given a < b, x_b ∗ y_b ∗ 2 and "),
            "{styled}"
        );
        assert!(styled.contains(r"weird{x}*2*$"), "{styled}");
        assert!(!styled.contains("Emphasis"), "{styled}");
    }
}
