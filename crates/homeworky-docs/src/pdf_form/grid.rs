//! Finds the empty cells in the last column of a table of questions.

use super::layout::{Line, PageLayout, Rect};
use super::matching::question_label;

/// How far apart the ends of two lines of one table may be.
const SLACK: f64 = 3.0;
const MAX_LINES: usize = 400;

/// The empty cells beside the questions of a table, one for each question.
///
/// Every row has to have a numbered question in its first cell, text in the cells between and
/// nothing in its last cell. Only the first row may hold headings instead. Any other table has
/// no such cells.
pub(super) fn answer_cells(layout: &PageLayout) -> Vec<Rect> {
    let upright = layout
        .obstacles
        .iter()
        .filter(|o| o.width() <= 2.0 && o.height() > 6.0);
    let upright = joined(upright.copied().collect(), true);
    let level = joined(layout.rules.clone(), false);
    let mut cells = Vec::new();
    let mut done: Vec<Rect> = Vec::new();
    for first in &upright {
        let mut sides: Vec<&Rect> = upright
            .iter()
            .filter(|s| (s.y0 - first.y0).abs() < SLACK && (s.y1 - first.y1).abs() < SLACK)
            .collect();
        sides.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        if sides.len() < 3 || done.iter().any(|d| d.overlaps(first)) {
            continue;
        }
        let last = sides[sides.len() - 1];
        let table = Rect::new(sides[0].x0 - 1.0, first.y0, last.x1 + 1.0, first.y1);
        done.push(table);
        cells.extend(cells_of(layout, &table, &sides, &level).unwrap_or_default());
    }
    cells
}

fn cells_of(
    layout: &PageLayout,
    table: &Rect,
    sides: &[&Rect],
    level: &[Rect],
) -> Option<Vec<Rect>> {
    let mut rows: Vec<f64> = Vec::new();
    for rule in level
        .iter()
        .filter(|r| r.y1 > table.y0 - SLACK && r.y0 < table.y1 + SLACK)
        .filter(|r| r.x0 < table.x1 && r.x1 > table.x0)
    {
        // A line over some of the columns makes cells that are hard to tell apart.
        if (rule.x0 - table.x0).abs() > SLACK || (rule.x1 - table.x1).abs() > SLACK {
            return None;
        }
        rows.push(f64::midpoint(rule.y0, rule.y1));
    }
    rows.sort_by(|a, b| b.total_cmp(a));
    let mut cells = Vec::new();
    for (index, pair) in rows.windows(2).enumerate() {
        let texts: Vec<Vec<&Line>> = sides
            .windows(2)
            .map(|s| texts_in(layout, &Rect::new(s[0].x1, pair[1], s[1].x0, pair[0])))
            .collect();
        let (last, others) = texts.split_last()?;
        let heading = index == 0 && !last.is_empty();
        if heading {
            continue;
        }
        let number = others[0].first().and_then(|l| {
            let text: String = l.cells.iter().map(|c| c.text.as_str()).collect();
            question_label(&text)
        });
        let whole = others.iter().flatten().all(|l| {
            // Text that runs over the border belongs to neither cell.
            sides
                .windows(2)
                .any(|s| l.x0() >= s[0].x0 - 1.0 && l.x1() <= s[1].x1 + 1.0)
        });
        if number.is_none() || !last.is_empty() || !whole || others.iter().any(Vec::is_empty) {
            return None;
        }
        let (left, right) = (sides[sides.len() - 2], sides[sides.len() - 1]);
        cells.push(Rect::new(
            left.x1 + 1.0,
            pair[1] + 1.0,
            right.x0 - 1.0,
            pair[0] - 1.0,
        ));
    }
    (cells.len() > 1).then_some(cells)
}

/// The printed lines that start in `cell`, top first.
fn texts_in<'a>(layout: &'a PageLayout, cell: &Rect) -> Vec<&'a Line> {
    let mut found: Vec<&Line> = layout
        .lines
        .iter()
        .filter(|l| l.y > cell.y0 && l.y < cell.y1 && l.x0() >= cell.x0 - 1.0 && l.x0() < cell.x1)
        .collect();
    found.sort_by(|a, b| b.y.total_cmp(&a.y));
    found
}

/// Joins the pieces of lines that some programs draw cell by cell.
fn joined(mut pieces: Vec<Rect>, upright: bool) -> Vec<Rect> {
    if pieces.len() > MAX_LINES {
        return Vec::new();
    }
    // Position across the line, then start and end along it.
    let side = |r: &Rect| {
        if upright {
            (f64::midpoint(r.x0, r.x1), r.y0, r.y1)
        } else {
            (f64::midpoint(r.y0, r.y1), r.x0, r.x1)
        }
    };
    pieces.sort_by(|a, b| side(a).1.total_cmp(&side(b).1));
    let mut lines: Vec<Rect> = Vec::new();
    for piece in pieces {
        let (at, from, _) = side(&piece);
        let same = lines.iter_mut().find(|l| {
            let (other, _, to) = side(l);
            (other - at).abs() < 1.5 && from <= to + SLACK
        });
        if let Some(line) = same {
            line.x0 = line.x0.min(piece.x0);
            line.y0 = line.y0.min(piece.y0);
            line.x1 = line.x1.max(piece.x1);
            line.y1 = line.y1.max(piece.y1);
        } else {
            lines.push(piece);
        }
    }
    lines
}
