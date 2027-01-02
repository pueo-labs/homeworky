//! Finds questions, blanks, choices and free space on pages that have no form fields.

use std::fmt::Write as _;

use super::layout::{Line, PageLayout, Rect};
use super::matching::{
    Header, compact, header_label, match_option, question_label, same_question, split_parts,
};
use super::pen;

/// Smallest text size used on a page.
const MIN_SIZE: f64 = 7.5;
const INK: &str = "0.05 0.15 0.55";
const PAGE_MARGIN: f64 = 36.0;

/// A numbered question found on a page.
#[derive(Clone, Debug)]
pub(super) struct Anchor {
    pub(super) page: usize,
    pub(super) number: u32,
    text: String,
    x0: f64,
    y: f64,
    size: f64,
}

/// Finds every numbered line.
pub(super) fn find_anchors(pages: &[Option<PageLayout>]) -> Vec<Anchor> {
    let mut anchors = Vec::new();
    for (page, layout) in pages.iter().enumerate() {
        let Some(layout) = layout.as_ref().filter(|l| l.reliable) else {
            continue;
        };
        for (index, line) in layout.lines.iter().enumerate() {
            let text = line.text();
            let Some((number, at)) = question_label(&text) else {
                continue;
            };
            let mut rest = text[at..].to_owned();
            if rest.trim().is_empty()
                && let Some(next) = layout.lines.get(index + 1)
                && (next.y - line.y).abs() < line.size * 0.3
            {
                // The number and its question are set apart by a tab.
                rest = next.text();
            }
            anchors.push(Anchor {
                page,
                number,
                text: compact(&rest),
                x0: line.x0(),
                y: line.y,
                size: line.size,
            });
        }
    }
    anchors
}

/// Finds the printed question for each answer's prompt. Unclear matches give `None`.
pub(super) fn match_anchors(anchors: &[Anchor], prompts: &[String]) -> Vec<Option<usize>> {
    let single = |mut hits: Vec<usize>, number: usize| {
        if hits.len() > 1 {
            hits.retain(|i| usize::try_from(anchors[*i].number) == Ok(number));
        }
        match hits.as_slice() {
            [only] => Some(*only),
            _ => None,
        }
    };
    let mut found: Vec<Option<usize>> = prompts
        .iter()
        .enumerate()
        .map(|(index, prompt)| {
            let first = prompt.lines().next().unwrap_or_default();
            let at = question_label(first).map_or(0, |(_, at)| at);
            let wanted = compact(&first[at..]);
            let hits = (0..anchors.len())
                .filter(|i| {
                    let text = &anchors[*i].text;
                    if wanted.is_empty() {
                        usize::try_from(anchors[*i].number) == Ok(index + 1)
                    } else {
                        same_question(text, &wanted)
                    }
                })
                .collect();
            single(hits, index + 1)
        })
        .collect();
    // Two answers can never share one question.
    for index in 0..found.len() {
        if let Some(anchor) = found[index]
            && found.iter().filter(|f| **f == Some(anchor)).count() > 1
        {
            for slot in &mut found {
                if *slot == Some(anchor) {
                    *slot = None;
                }
            }
        }
    }
    found
}

/// The question a box on `page` belongs to: the nearest one above it in the same column.
pub(super) fn anchor_above(anchors: &[Anchor], page: usize, area: &Rect) -> Option<usize> {
    let here = || anchors.iter().enumerate().filter(|(_, a)| a.page == page);
    let column = here()
        .filter(|(_, a)| a.x0 <= area.x0 + 4.0)
        .map(|(_, a)| a.x0)
        .fold(f64::NEG_INFINITY, f64::max);
    here()
        .filter(|(_, a)| a.x0 <= area.x0 + 4.0 && column - a.x0 < 60.0)
        .filter(|(_, a)| a.y >= area.y0 - 4.0 && a.y - area.y1 < 150.0)
        .min_by(|(_, a), (_, b)| a.y.total_cmp(&b.y))
        .map(|(i, _)| i)
}

/// The text just left of a box, or directly above it.
pub(super) fn label_before(layout: &PageLayout, area: &Rect) -> Option<String> {
    let same_row = |l: &&Line| l.y > area.y0 - 3.0 && l.y < area.y1;
    layout
        .lines
        .iter()
        .filter(same_row)
        .filter(|l| l.x1() <= area.x0 + 3.0 && area.x0 - l.x1() < 60.0)
        .max_by(|a, b| a.x1().total_cmp(&b.x1()))
        .or_else(|| {
            layout
                .lines
                .iter()
                .filter(|l| l.y >= area.y1 - 1.0 && l.y - area.y1 < 10.0)
                .find(|l| (l.x0() - area.x0).abs() < 12.0)
        })
        .map(Line::text)
}

/// The text just right of a checkbox or radio button, up to the next button.
pub(super) fn label_after(layout: &PageLayout, area: &Rect, next: Option<f64>) -> Option<String> {
    let line = layout
        .lines
        .iter()
        .filter(|l| l.y > area.y0 - 4.0 && l.y < area.y1)
        .filter(|l| l.x1() > area.x1)
        .find(|l| {
            l.cells
                .iter()
                .any(|c| c.x0 >= area.x1 - 2.0 && c.x0 - area.x1 < 20.0)
        })?;
    let text: String = line
        .cells
        .iter()
        .filter(|c| c.x0 >= area.x1 - 2.0 && next.is_none_or(|n| c.x0 < n - 1.0))
        .map(|c| c.text.as_str())
        .collect();
    Some(text.trim().to_owned()).filter(|t| !t.is_empty())
}

/// One place to write on a line.
#[derive(Clone, Copy, Debug)]
struct Blank {
    x0: f64,
    x1: f64,
    /// Baseline for the answer.
    y: f64,
    size: f64,
    /// Nothing else is printed on this row.
    alone: bool,
}

/// What happened to an answer that was tried on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Placed,
    /// A choice was circled but the answer also holds a reason that is not on the page.
    Circled,
    NoRoom,
    NoBlank,
    Unclear,
}

/// Writes on a copy of the pages, keeping track of the space already used.
pub(super) struct Board<'a> {
    pages: &'a mut [Option<PageLayout>],
    anchors: &'a [Anchor],
    /// Drawing operators to add to each page.
    pub(super) ink: Vec<String>,
}

struct Region {
    left: f64,
    right: f64,
    bottom: f64,
    /// Indexes into the page's lines, top to bottom.
    lines: Vec<usize>,
    /// Baseline and size of the last printed line of the question itself.
    question_end: (f64, f64),
}

impl<'a> Board<'a> {
    pub(super) fn new(pages: &'a mut [Option<PageLayout>], anchors: &'a [Anchor]) -> Self {
        let ink = vec![String::new(); pages.len()];
        Self {
            pages,
            anchors,
            ink,
        }
    }

    /// Fills the `Name: ____` or `Date: ____` blanks. Returns whether any was filled.
    pub(super) fn header(&mut self, header: Header, text: &str) -> bool {
        let mut any = false;
        for page in 0..self.pages.len() {
            let Some(layout) = self.pages[page].as_ref().filter(|l| l.reliable) else {
                continue;
            };
            let mut blanks = Vec::new();
            for line in &layout.lines {
                blanks.extend(text_blanks(line));
            }
            blanks.extend(rule_blanks(layout));
            let wanted: Vec<Blank> = blanks
                .into_iter()
                .filter(|b| left_label(layout, b).and_then(|l| header_label(&l)) == Some(header))
                .collect();
            for blank in wanted {
                any |= self.write_lines(page, &[blank], text);
            }
        }
        any
    }

    /// Tries to put one answer at its question.
    pub(super) fn answer(&mut self, anchor_index: usize, text: &str) -> Outcome {
        let anchor = &self.anchors[anchor_index];
        let page = anchor.page;
        let Some(layout) = self.pages[page].as_ref() else {
            return Outcome::Unclear;
        };
        let region = region(layout, self.anchors, anchor);
        let groups = blank_groups(layout, &region);
        if !groups.is_empty() {
            let Some(parts) = split_parts(text, groups.len()) else {
                return Outcome::Unclear;
            };
            let (ink, obstacles) = (self.ink[page].len(), layout.obstacles.len());
            for (group, part) in groups.iter().zip(&parts) {
                if !self.write_lines(page, group, part) {
                    // All or nothing: half an answer on the page would mislead.
                    self.ink[page].truncate(ink);
                    if let Some(layout) = self.pages[page].as_mut() {
                        layout.obstacles.truncate(obstacles);
                    }
                    return Outcome::NoRoom;
                }
            }
            return Outcome::Placed;
        }
        let choices = choices(layout, &region);
        if choices.len() > 1 {
            let texts: Vec<Vec<String>> = choices.iter().map(|c| vec![c.0.clone()]).collect();
            return match match_option(text, &texts) {
                Some(found) if is_covered(layout, &choices[found.index].1) => Outcome::NoRoom,
                Some(found) => {
                    circle(&mut self.ink[page], &choices[found.index].1);
                    if found.has_more {
                        Outcome::Circled
                    } else {
                        Outcome::Placed
                    }
                }
                None => Outcome::Unclear,
            };
        }
        self.free_space(page, &region, text)
    }

    /// Writes `text` over one or more stacked blanks when it fits without touching anything.
    fn write_lines(&mut self, page: usize, blanks: &[Blank], text: &str) -> bool {
        let Some(layout) = self.pages[page].as_mut() else {
            return false;
        };
        let text = if blanks.len() == 1 {
            text.replace('\n', "; ")
        } else {
            text.to_owned()
        };
        let widths: Vec<f64> = blanks.iter().map(|b| b.x1 - b.x0 - 4.0).collect();
        let mut size = blanks.iter().map(|b| b.size).fold(18.0, f64::min).max(10.0);
        while size >= MIN_SIZE {
            let lines = pen::wrap(&text, size, &widths);
            let spots: Vec<Rect> = lines
                .iter()
                .zip(blanks)
                .map(|(line, b)| {
                    let x = b.x0 + 2.0;
                    Rect::new(x, b.y + 0.5, x + pen::width(line, size), b.y + size * 0.74)
                })
                .collect();
            let unbroken = blanks.len() > 1 || lines.len() == 1;
            if unbroken
                && !lines.is_empty()
                && lines.len() <= blanks.len()
                && spots.iter().all(|s| is_free(layout, s))
            {
                let ink = &mut self.ink[page];
                let _ = writeln!(ink, "{INK} rg");
                for (line, b) in lines.iter().zip(blanks) {
                    pen::show_at(ink, line, size, b.x0 + 2.0, b.y);
                }
                layout.obstacles.extend(spots);
                return true;
            }
            size -= 0.5;
        }
        false
    }

    /// Writes below the question when the sheet leaves clear empty space there.
    fn free_space(&mut self, page: usize, region: &Region, text: &str) -> Outcome {
        let Some(layout) = self.pages[page].as_mut() else {
            return Outcome::Unclear;
        };
        let (base, printed) = region.question_end;
        let top = base - printed * 0.35;
        let start = printed.clamp(9.0, 14.0);
        let bottom = region
            .lines
            .iter()
            .map(|i| layout.lines[*i].rect().y1)
            .filter(|y| *y < top)
            .fold(region.bottom, f64::max);
        // Less than about two lines of space was not left there for an answer.
        if top - bottom < (printed * 2.0).max(24.0) {
            return Outcome::NoBlank;
        }
        let (x, width) = (region.left + 14.0, region.right - region.left - 14.0);
        let mut size = start;
        while size >= 8.0 {
            let lines = pen::wrap(text, size, &[width]);
            let step = size * 1.25;
            let rows = f64::from(u32::try_from(lines.len()).unwrap_or(u32::MAX));
            let longest = lines
                .iter()
                .map(|l| pen::width(l, size))
                .fold(0.0, f64::max);
            let area = Rect::new(x, top - rows * step - 4.0, x + longest, top);
            if area.y0 >= bottom && longest <= width && is_free(layout, &area) {
                let ink = &mut self.ink[page];
                let _ = writeln!(ink, "{INK} rg");
                let mut y = top - step;
                for line in &lines {
                    pen::show_at(ink, line, size, x, y);
                    y -= step;
                }
                layout.obstacles.push(area);
                return Outcome::Placed;
            }
            size -= 0.5;
        }
        Outcome::NoRoom
    }
}

fn is_blank_mark(text: &str) -> bool {
    text == "_"
}

/// Whether nothing is printed inside `area`.
fn is_free(layout: &PageLayout, area: &Rect) -> bool {
    if area.x0 < layout.visible.x0 + 4.0
        || area.x1 > layout.visible.x1 - 4.0
        || area.y0 < layout.visible.y0 + 4.0
        || area.y1 > layout.visible.y1 - 4.0
    {
        return false;
    }
    !layout.obstacles.iter().any(|o| o.overlaps(area))
        && !layout.rules.iter().any(|r| r.overlaps(area))
        && !layout.lines.iter().any(|line| {
            line.rect().overlaps(area)
                && line.cells.iter().any(|c| {
                    !c.text.trim().is_empty()
                        && !is_blank_mark(&c.text)
                        && c.x0 < area.x1
                        && area.x0 < c.x1
                })
        })
}

/// Whether a picture or another drawing lies over `area`.
fn is_covered(layout: &PageLayout, area: &Rect) -> bool {
    layout.obstacles.iter().any(|o| o.overlaps(area))
}

/// Runs of at least three underscores in a line.
fn text_blanks(line: &Line) -> Vec<Blank> {
    let mut blanks = Vec::new();
    let mut start = None;
    for index in 0..=line.cells.len() {
        let marked = line
            .cells
            .get(index)
            .is_some_and(|c| !c.text.is_empty() && c.text.chars().all(|ch| ch == '_'));
        match (marked, start) {
            (true, None) => start = Some(index),
            (false, Some(from)) => {
                let run = &line.cells[from..index];
                let (x0, x1) = (run[0].x0, run[run.len() - 1].x1);
                if run.len() >= 3 || x1 - x0 >= 20.0 {
                    let others = line
                        .cells
                        .iter()
                        .enumerate()
                        .any(|(i, c)| !(from..index).contains(&i) && !c.text.trim().is_empty());
                    blanks.push(Blank {
                        x0,
                        x1,
                        y: line.y + 1.0,
                        size: line.size,
                        alone: !others,
                    });
                }
                start = None;
            }
            _ => {}
        }
    }
    blanks
}

/// Drawn horizontal lines that look like writing lines, not underlines or table borders.
fn rule_blanks(layout: &PageLayout) -> Vec<Blank> {
    let mut rules: Vec<Rect> = Vec::new();
    let mut sorted = layout.rules.clone();
    sorted.sort_by(|a, b| b.y0.total_cmp(&a.y0).then(a.x0.total_cmp(&b.x0)));
    for rule in sorted {
        // Some programs draw one line in short pieces, or twice.
        if let Some(last) = rules.last_mut()
            && (last.y0 - rule.y0).abs() < 1.0
            && rule.x0 <= last.x1 + 1.5
        {
            last.x1 = last.x1.max(rule.x1);
        } else {
            rules.push(rule);
        }
    }
    rules
        .into_iter()
        .filter(|r| r.width() >= 24.0)
        .filter(|r| {
            let underline = layout.lines.iter().any(|l| {
                let shared = l.x1().min(r.x1) - l.x0().max(r.x0);
                l.y > r.y0 - 1.0 && l.y < r.y1 + 5.0 && shared > 2.0
            });
            let bordered = layout.obstacles.iter().any(|o| {
                o.width() <= 2.0
                    && o.height() > 6.0
                    && o.x1 >= r.x0 - 2.0
                    && o.x0 <= r.x1 + 2.0
                    && o.y0 <= r.y1 + 1.0
                    && o.y1 >= r.y0 - 1.0
            });
            !underline && !bordered
        })
        .map(|r| {
            let row = || {
                layout
                    .lines
                    .iter()
                    .filter(move |l| l.y > r.y0 - 4.0 && l.y < r.y1 + 8.0)
            };
            Blank {
                x0: r.x0,
                x1: r.x1,
                y: r.y1 + 2.0,
                size: row().map(|l| l.size).reduce(f64::max).unwrap_or(12.0),
                alone: row().next().is_none(),
            }
        })
        .collect()
}

/// The printed text directly left of a blank on the same row.
fn left_label(layout: &PageLayout, blank: &Blank) -> Option<String> {
    let line = layout
        .lines
        .iter()
        .filter(|l| (l.y - blank.y).abs() < 6.0 && l.x0() < blank.x0)
        .max_by(|a, b| a.x0().total_cmp(&b.x0()))?;
    let before: Vec<&str> = line
        .cells
        .iter()
        .filter(|c| c.x1 <= blank.x0 + 2.0)
        .map(|c| c.text.as_str())
        .collect();
    let start = before
        .iter()
        .rposition(|t| is_blank_mark(t))
        .map_or(0, |i| i + 1);
    let end = line.cells.iter().rfind(|c| c.x1 <= blank.x0 + 2.0)?.x1;
    (blank.x0 - end < 40.0).then(|| before[start..].concat())
}

fn region(layout: &PageLayout, anchors: &[Anchor], anchor: &Anchor) -> Region {
    let here = || {
        anchors
            .iter()
            .filter(|a| a.page == anchor.page && (a.y - anchor.y).abs() > 1.0)
    };
    let right = anchors
        .iter()
        .filter(|a| a.page == anchor.page && a.x0 > anchor.x0 + 100.0)
        .map(|a| a.x0 - 8.0)
        .fold(layout.visible.x1 - PAGE_MARGIN, f64::min);
    let bottom = here()
        .filter(|a| a.y < anchor.y && (a.x0 - anchor.x0).abs() < 60.0)
        .map(|a| a.y + a.size * 0.9)
        .fold(layout.visible.y0 + PAGE_MARGIN, f64::max);
    let mut lines = Vec::new();
    let (mut last, mut question_end) = (anchor.y, (anchor.y, anchor.size));
    let mut in_question = true;
    for (index, line) in layout.lines.iter().enumerate() {
        if line.y > anchor.y + 2.0
            || line.y < bottom
            || line.x0() < anchor.x0 - 4.0
            || line.x0() >= right
        {
            continue;
        }
        let gap = last - line.y;
        let has_blank = !text_blanks(line).is_empty();
        if gap > line.size * 2.2 && !has_blank {
            // Text after a wide gap is a new heading or note, not this question.
            return Region {
                left: anchor.x0,
                right,
                bottom: bottom.max(line.rect().y1),
                lines,
                question_end,
            };
        }
        in_question &= gap <= line.size * 1.8;
        if in_question {
            question_end = (line.y, line.size);
        }
        last = line.y;
        lines.push(index);
    }
    Region {
        left: anchor.x0,
        right,
        bottom,
        lines,
        question_end,
    }
}

/// Blanks of a question, with stacked writing lines joined into one group.
fn blank_groups(layout: &PageLayout, region: &Region) -> Vec<Vec<Blank>> {
    let mut blanks: Vec<Blank> = region
        .lines
        .iter()
        .flat_map(|i| text_blanks(&layout.lines[*i]))
        .collect();
    let top = region
        .lines
        .first()
        .map_or(region.question_end.0, |i| layout.lines[*i].y);
    if blanks.is_empty() {
        let mut last = region.question_end.0;
        for blank in rule_blanks(layout) {
            let inside = blank.x0 >= region.left - 4.0
                && blank.x0 < region.right
                && blank.y <= top + 4.0
                && blank.y > region.bottom - 12.0;
            // A line far below the question is a footer, not a blank.
            if inside && last - blank.y < 60.0 {
                last = last.min(blank.y);
                blanks.push(blank);
            }
        }
    }
    if blanks.is_empty() {
        return answer_box(layout, region).map_or_else(Vec::new, |b| vec![b]);
    }
    let mut groups: Vec<Vec<Blank>> = Vec::new();
    for blank in blanks {
        if let Some(group) = groups.last_mut()
            && let Some(above) = group.last()
            && blank.alone
            && (10.0..=50.0).contains(&(above.y - blank.y))
        {
            group.push(blank);
        } else {
            groups.push(vec![blank]);
        }
    }
    groups
}

/// The single empty outlined box of a question, as writing lines inside it.
fn answer_box(layout: &PageLayout, region: &Region) -> Option<Vec<Blank>> {
    let top = region.lines.first().map(|i| layout.lines[*i].y)?;
    let mut inside = layout.boxes.iter().filter(|b| {
        b.width() >= 20.0
            && b.height() >= 14.0
            && b.x0 >= region.left - 4.0
            && b.x0 < region.right
            && b.y0 < top
            && b.y1 > region.bottom
    });
    let found = inside.next()?;
    let empty = Rect::new(
        found.x0 + 1.0,
        found.y0 + 1.0,
        found.x1 - 1.0,
        found.y1 - 1.0,
    );
    if inside.next().is_some() || !is_free(layout, &empty) {
        return None;
    }
    let size = region
        .question_end
        .1
        .clamp(10.0, 18.0)
        .min(found.height() * 0.7);
    let step = size * 1.3;
    let mut y = found.y1 - step;
    if found.height() < step * 2.0 {
        y = found.y0 + (found.height() - size * 0.72) / 2.0;
    }
    let mut rows = Vec::new();
    while y > found.y0 + 2.0 {
        rows.push(Blank {
            x0: found.x0 + 2.0,
            x1: found.x1 - 2.0,
            y,
            size,
            alone: true,
        });
        y -= step;
    }
    Some(rows).filter(|r| !r.is_empty())
}

/// Lettered choices of a question, with the spot to circle for each.
fn choices(layout: &PageLayout, region: &Region) -> Vec<(String, Rect)> {
    let mut found: Vec<(char, String, Rect)> = Vec::new();
    for line in region.lines.iter().map(|i| &layout.lines[*i]) {
        let cells = &line.cells;
        for (index, cell) in cells.iter().enumerate() {
            let starts = index == 0 || cells[index - 1].text.trim().is_empty();
            let marked = cells
                .get(index + 1)
                .is_some_and(|c| matches!(c.text.as_str(), ")" | "."));
            let spaced = cells
                .get(index + 2)
                .is_none_or(|c| c.text.trim().is_empty() || c.x0 - cells[index + 1].x1 > 1.0);
            let letter = cell.text.chars().next().map(|c| c.to_ascii_lowercase());
            if let Some(letter @ 'a'..='h') = letter
                && cell.text.len() == 1
                && starts
                && marked
                && spaced
            {
                let spot = Rect::new(
                    cell.x0 - 3.0,
                    line.y - line.size * 0.25,
                    cell.x1 + 3.0,
                    line.y + line.size * 0.85,
                );
                found.push((letter, String::new(), spot));
            }
            if let Some((_, text, _)) = found.last_mut() {
                text.push_str(&cell.text);
            }
        }
        if let Some((_, text, _)) = found.last_mut() {
            text.push(' ');
        }
    }
    let in_order = ('a'..='h')
        .zip(&found)
        .all(|(want, (got, _, _))| want == *got);
    if !in_order {
        return Vec::new();
    }
    found
        .into_iter()
        .map(|(_, text, spot)| (text.trim().to_owned(), spot))
        .collect()
}

fn circle(ink: &mut String, area: &Rect) {
    let (cx, cy) = (
        f64::midpoint(area.x0, area.x1),
        f64::midpoint(area.y0, area.y1),
    );
    let radius = (area.width().max(area.height())) / 2.0;
    let k = radius * 0.5523;
    let _ = writeln!(
        ink,
        "{INK} RG 1.3 w {:.2} {cy:.2} m \
         {:.2} {:.2} {:.2} {:.2} {cx:.2} {:.2} c \
         {:.2} {:.2} {:.2} {:.2} {:.2} {cy:.2} c \
         {:.2} {:.2} {:.2} {:.2} {cx:.2} {:.2} c \
         {:.2} {:.2} {:.2} {:.2} {:.2} {cy:.2} c S",
        cx + radius,
        cx + radius,
        cy + k,
        cx + k,
        cy + radius,
        cy + radius,
        cx - k,
        cy + radius,
        cx - radius,
        cy + k,
        cx - radius,
        cx - radius,
        cy - k,
        cx - k,
        cy - radius,
        cy - radius,
        cx + k,
        cy - radius,
        cx + radius,
        cy - k,
        cx + radius,
    );
}
