//! Finds blanks, choices and free space on pages without form fields, and writes there.

use std::fmt::Write as _;

use super::grid;
use super::layout::{Line, PageLayout, Rect};
use super::matching::{
    self, Header, asks_for_drawing, is_about_a_figure, match_option, split_labeled,
};
use super::owner::{Blank, Key, Map, Slot, Spot, blank_run};
use super::pen;

/// Smallest text size used on a page.
const MIN_SIZE: f64 = 7.5;
const INK: &str = "0.05 0.15 0.55";
const PAGE_MARGIN: f64 = 36.0;

/// What happened to an answer that was tried on the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Placed,
    /// Only the last step of the answer is in its place.
    Final(String),
    /// The choice is marked, without the reason that the answer gives.
    Marked,
    /// The same with a letter in a blank.
    Letter(String),
    NoRoom,
    NoBlank,
    Unclear,
    /// The place could be a figure, or is meant for a drawing.
    Drawing,
}

/// Writes on a copy of the pages, keeping track of the space already used.
pub(super) struct Board<'a> {
    pages: &'a mut [Option<PageLayout>],
    map: &'a Map,
    /// Drawing operators to add to each page.
    pub(super) ink: Vec<String>,
    /// Page and area of everything written since [`Board::take_marks`].
    marks: Vec<(usize, Rect)>,
    /// What the last answer looks like in its one place.
    written: Option<String>,
}

impl<'a> Board<'a> {
    pub(super) fn new(pages: &'a mut [Option<PageLayout>], map: &'a Map) -> Self {
        let ink = vec![String::new(); pages.len()];
        Self {
            pages,
            map,
            ink,
            marks: Vec::new(),
            written: None,
        }
    }

    /// Where the last name, date or answer was written.
    pub(super) fn take_marks(&mut self) -> Vec<(usize, Rect)> {
        std::mem::take(&mut self.marks)
    }

    /// What was written for the last answer, when it has one place.
    pub(super) fn take_written(&mut self) -> Option<String> {
        self.written.take()
    }

    /// Fills the `Name: ____` or `Date: ____` line of each page that has exactly one.
    /// Returns whether any was filled.
    pub(super) fn header(&mut self, header: Header, text: &str) -> bool {
        let map = self.map;
        let mut any = false;
        for page in 0..self.pages.len() {
            let slots = map.slots(page);
            let mut wanted = (0..slots.len()).filter(|i| map.header(page, *i) == Some(header));
            if let (Some(only), None) = (wanted.next(), wanted.next())
                && self.write_lines(page, &slots[only].rows, text)
            {
                self.marks.push((page, slots[only].rect));
                any = true;
            }
        }
        any
    }

    /// Tries to put one answer at its question.
    pub(super) fn answer(&mut self, index: usize, prompt: &str, text: &str) -> Outcome {
        let map = self.map;
        self.written = None;
        let anchor = &map.anchors[index];
        let page = anchor.page;
        let (left, top) = (anchor.x0, anchor.y);
        let slots = map.slots(page);
        let (mut mine, mut keys): (Vec<&Slot>, Vec<Option<Key>>) = (Vec::new(), Vec::new());
        for (at, slot) in slots.iter().enumerate() {
            if let Spot::Question { anchor, key } = map.locate(page, at)
                && anchor == index
            {
                mine.push(slot);
                keys.push(key);
            }
        }
        let drawing = asks_for_drawing(prompt);
        if mine.iter().any(|s| s.drawn) && (drawing || is_about_a_figure(prompt)) {
            return Outcome::Drawing;
        }
        if !mine.is_empty() {
            let whole = parts_for(text, &keys).map_or(Outcome::Unclear, |parts| {
                self.write_all(page, &mine, &parts)
            });
            if whole != Outcome::Placed
                && let Some(last) = last_step(text, &keys)
                && self.write_all(page, &mine, std::slice::from_ref(&last)) == Outcome::Placed
            {
                return Outcome::Final(last);
            }
            let asked = matching::asks_for_a_letter(prompt) || map.wants_a_letter(index);
            if whole == Outcome::NoRoom
                && keys == [None]
                && asked
                && let Some(letter) = matching::leading_letter(text)
                && self.write_all(page, &mine, std::slice::from_ref(&letter)) == Outcome::Placed
            {
                return Outcome::Letter(letter);
            }
            return whole;
        }
        let Some(layout) = self.pages[page].as_ref() else {
            return Outcome::Unclear;
        };
        let region = region(map, layout, index);
        let unclear =
            |at: usize| map.locate(page, at) == Spot::Unclear && map.header(page, at).is_none();
        // A blank or box near the question that is not clearly its own.
        let doubtful = slots
            .iter()
            .enumerate()
            .any(|(at, s)| s.rect.overlaps(&region) && unclear(at))
            || layout.boxes.iter().any(|b| {
                let around = b.x0 <= left && b.x1 > left && b.y0 <= top && b.y1 > top;
                b.overlaps(&region) && !around
            });
        if doubtful || !map.numbers_come_first(page) {
            return Outcome::Unclear;
        }
        let choices = choices(layout, &region);
        if choices.len() > 1 {
            let texts: Vec<Vec<String>> = choices.iter().map(|c| vec![c.0.clone()]).collect();
            return match match_option(text, &texts).filter(|m| !m.has_more || m.agrees) {
                Some(found) if is_covered(layout, &choices[found.index].1) => Outcome::NoRoom,
                Some(found) => {
                    circle(&mut self.ink[page], &choices[found.index].1);
                    self.marks.push((page, choices[found.index].1));
                    if found.has_more {
                        Outcome::Marked
                    } else {
                        Outcome::Placed
                    }
                }
                None => Outcome::Unclear,
            };
        }
        if drawing || map.wants_marks(index) {
            return Outcome::Drawing;
        }
        if !map.leaves_space(index) {
            return Outcome::NoBlank;
        }
        let end = anchor.end;
        self.free_space(page, &region, end, text)
    }

    /// Writes one part into each slot, or nothing at all.
    fn write_all(&mut self, page: usize, slots: &[&Slot], parts: &[String]) -> Outcome {
        let ink = self.ink[page].len();
        let obstacles = self.pages[page].as_ref().map_or(0, |l| l.obstacles.len());
        for (slot, part) in slots.iter().zip(parts) {
            if !self.write_lines(page, &slot.rows, part) {
                // Half an answer on the page would mislead.
                self.ink[page].truncate(ink);
                if let Some(layout) = self.pages[page].as_mut() {
                    layout.obstacles.truncate(obstacles);
                }
                return Outcome::NoRoom;
            }
        }
        self.marks.extend(slots.iter().map(|s| (page, s.rect)));
        if let [only] = parts {
            self.written = Some(only.clone());
        }
        Outcome::Placed
    }

    /// Writes `text` over one or more stacked blanks when it fits without touching anything.
    fn write_lines(&mut self, page: usize, blanks: &[Blank], text: &str) -> bool {
        let Some(layout) = self.pages[page].as_mut() else {
            return false;
        };
        let widths: Vec<f64> = blanks.iter().map(|b| b.x1 - b.x0 - 4.0).collect();
        let mut size = blanks.iter().map(|b| b.size).fold(18.0, f64::min).max(10.0);
        while size >= MIN_SIZE {
            let lines = pen::wrap(text, size, &widths);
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
    fn free_space(
        &mut self,
        page: usize,
        region: &Rect,
        (base, printed): (f64, f64),
        text: &str,
    ) -> Outcome {
        let Some(layout) = self.pages[page].as_mut() else {
            return Outcome::Unclear;
        };
        let top = base - printed * 0.35;
        let start = printed.clamp(9.0, 14.0);
        let bottom = layout
            .lines
            .iter()
            .filter(|l| l.x0() < region.x1 && l.x1() > region.x0)
            .map(|l| l.rect().y1)
            .filter(|y| *y < top)
            .fold(region.y0, f64::max);
        // Less than about two lines of space was not left there for an answer.
        if top - bottom < (printed * 2.0).max(24.0) {
            return Outcome::NoBlank;
        }
        let (x, width) = (region.x0 + 14.0, region.width() - 14.0);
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
                self.marks.push((page, area));
                return Outcome::Placed;
            }
            size -= 0.5;
        }
        Outcome::NoRoom
    }
}

/// The part of a page between a question and the next one.
fn region(map: &Map, layout: &PageLayout, index: usize) -> Rect {
    let anchor = &map.anchors[index];
    let right = map
        .column_end(index)
        .map_or(layout.visible.x1 - PAGE_MARGIN, |x| x - 8.0);
    let bottom = map
        .next_below(index)
        .map_or(layout.visible.y0 + PAGE_MARGIN, |y| y + anchor.end.1 * 0.9);
    Rect::new(
        anchor.x0,
        bottom,
        right.max(anchor.x0 + 1.0),
        anchor.y.max(bottom + 1.0),
    )
}

/// Applies the whole-page check to a sheet without form fields.
pub(super) fn settle(map: &mut Map, layouts: &[Option<PageLayout>], prompts: &[String]) {
    let has_choices: Vec<bool> = (0..map.anchors.len())
        .map(|index| {
            layouts[map.anchors[index].page]
                .as_ref()
                .is_some_and(|l| choices(l, &region(map, l, index)).len() > 1)
        })
        .collect();
    let mut figures = vec![false; map.anchors.len()];
    for (prompt, anchor) in prompts.iter().zip(&map.matched) {
        if let Some(anchor) = anchor {
            figures[*anchor] = asks_for_drawing(prompt) || is_about_a_figure(prompt);
        }
    }
    map.settle(layouts, &has_choices, &figures);
}

/// Whether the cell at `index` is part of a printed blank.
fn is_blank_mark(line: &Line, index: usize) -> bool {
    let text = |i: usize| line.cells.get(i).map(|c| c.text.as_str());
    match text(index) {
        Some("_" | "\u{2026}") => true,
        Some(".") => {
            text(index + 1) == Some(".") || index.checked_sub(1).and_then(text) == Some(".")
        }
        _ => false,
    }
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
                && line.cells.iter().enumerate().any(|(i, c)| {
                    !c.text.trim().is_empty()
                        && !is_blank_mark(line, i)
                        && c.x0 < area.x1
                        && area.x0 < c.x1
                })
        })
}

/// Whether a picture or another drawing lies over `area`.
fn is_covered(layout: &PageLayout, area: &Rect) -> bool {
    layout.obstacles.iter().any(|o| o.overlaps(area))
}

/// Printed blanks in a line.
fn text_blanks(line: &Line) -> Vec<Blank> {
    let mut blanks = Vec::new();
    let mut at = 0;
    while at < line.cells.len() {
        let run = blank_run(line, at);
        if run == 0 {
            at += 1;
            continue;
        }
        let others = line
            .cells
            .iter()
            .enumerate()
            .any(|(i, c)| !(at..at + run).contains(&i) && !c.text.trim().is_empty());
        blanks.push(Blank {
            x0: line.cells[at].x0,
            x1: line.cells[at + run - 1].x1,
            y: line.y + 1.0,
            size: line.size,
            alone: !others,
        });
        at += run;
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

/// Finds every place to write on a page: blanks, writing lines and empty boxes.
pub(super) fn find_slots(layout: &PageLayout) -> Vec<Slot> {
    let printed = layout.lines.iter().flat_map(text_blanks);
    let mut blanks: Vec<(Blank, bool)> = printed.map(|b| (b, false)).collect();
    blanks.extend(rule_blanks(layout).into_iter().map(|b| (b, true)));
    blanks.sort_by(|(a, _), (b, _)| b.y.total_cmp(&a.y).then(a.x0.total_cmp(&b.x0)));
    let mut slots: Vec<Slot> = Vec::new();
    for (blank, drawn) in blanks {
        let area = Rect::new(
            blank.x0,
            blank.y - 2.0,
            blank.x1,
            blank.y + blank.size * 0.75,
        );
        // Writing lines right below each other are one place.
        let above = slots.iter_mut().rev().take(8).find(|s| {
            s.rows.last().is_some_and(|last| {
                blank.alone
                    && (last.x0 - blank.x0).abs() < 4.0
                    && (last.x1 - blank.x1).abs() < 4.0
                    && (10.0..=50.0).contains(&(last.y - blank.y))
                    && !layout.lines.iter().any(|l| {
                        l.y < last.y - 3.0
                            && l.y > blank.y
                            && l.x0() < blank.x1
                            && l.x1() > blank.x0
                    })
            })
        });
        if let Some(slot) = above {
            slot.rect = Rect::new(slot.rect.x0, area.y0, slot.rect.x1, slot.rect.y1);
            slot.rows.push(blank);
        } else {
            slots.push(Slot {
                rect: area,
                button: false,
                outline: false,
                drawn,
                rows: vec![blank],
            });
        }
    }
    let mut boxes: Vec<&Rect> = Vec::new();
    for area in &layout.boxes {
        let same = |b: &&Rect| (b.x0 - area.x0).abs() < 2.0 && (b.y0 - area.y0).abs() < 2.0;
        if !boxes.iter().any(same)
            && let Some(rows) = box_rows(layout, area)
        {
            boxes.push(area);
            slots.push(Slot {
                rect: *area,
                button: false,
                outline: true,
                drawn: true,
                rows,
            });
        }
    }
    for area in grid::answer_cells(layout) {
        if !slots.iter().any(|s| s.rect.overlaps(&area))
            && let Some(rows) = box_rows(layout, &area)
        {
            slots.push(Slot {
                rect: area,
                button: false,
                outline: true,
                drawn: true,
                rows,
            });
        }
    }
    slots
}

/// Writing lines inside an empty outlined box.
fn box_rows(layout: &PageLayout, area: &Rect) -> Option<Vec<Blank>> {
    if area.width() < 20.0 || area.height() < 14.0 {
        return None;
    }
    let inside = Rect::new(area.x0 + 1.0, area.y0 + 1.0, area.x1 - 1.0, area.y1 - 1.0);
    if !is_free(layout, &inside) {
        return None;
    }
    // The size of the text around the box, so that the answer looks at home.
    let printed = layout
        .lines
        .iter()
        .filter(|l| l.y > area.y0)
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .map_or(12.0, |l| l.size);
    let size = printed.clamp(10.0, 18.0).min(area.height() * 0.7);
    let step = size * 1.3;
    let mut y = area.y1 - step;
    if area.height() < step * 2.0 {
        y = area.y0 + (area.height() - size * 0.72) / 2.0;
    }
    let mut rows = Vec::new();
    while y > area.y0 + 2.0 {
        rows.push(Blank {
            x0: area.x0 + 2.0,
            x1: area.x1 - 2.0,
            y,
            size,
            alone: true,
        });
        y -= step;
    }
    Some(rows).filter(|r| !r.is_empty())
}

/// What goes into each place of a question, or `None` when that is not clear.
///
/// One place takes the whole answer. Several places, or one place with a label of its own, take
/// only the parts of the answer that carry exactly their labels.
pub(super) fn parts_for(answer: &str, keys: &[Option<Key>]) -> Option<Vec<String>> {
    if let [key] = keys
        && key.as_ref().is_none_or(|k| !k.strict)
    {
        let value = match key {
            Some(key) => matching::value_for(answer, &key.text)?,
            None => answer.to_owned(),
        };
        return Some(vec![value]);
    }
    let labels: Option<Vec<String>> = keys
        .iter()
        .map(|k| k.as_ref().map(|k| k.text.clone()))
        .collect();
    split_labeled(answer, &labels?)
}

/// The last step of an answer, for the one place of a question that the whole answer does not fit.
pub(super) fn last_step(answer: &str, keys: &[Option<Key>]) -> Option<String> {
    let [key] = keys else {
        return None;
    };
    if key.as_ref().is_some_and(|k| k.strict) {
        return None;
    }
    matching::final_answer(answer, key.as_ref().map(|k| k.text.as_str()))
}

/// Lettered choices of a question, with the spot to circle for each.
fn choices(layout: &PageLayout, region: &Rect) -> Vec<(String, Rect)> {
    let mut found: Vec<(char, String, Rect)> = Vec::new();
    let mut last = region.y1;
    for line in &layout.lines {
        if line.y > region.y1 + 2.0
            || line.y < region.y0
            || line.x0() < region.x0 - 4.0
            || line.x0() >= region.x1
        {
            continue;
        }
        if last - line.y > line.size * 2.2 {
            // Text after a wide gap is a new heading or note, not this question.
            break;
        }
        last = line.y;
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

/// Draws an orange frame around something that was written.
pub(super) fn frame(ink: &mut String, area: &Rect) {
    let _ = writeln!(
        ink,
        "0.9 0.35 0 RG 1.5 w {:.2} {:.2} {:.2} {:.2} re S",
        area.x0 - 3.0,
        area.y0 - 3.0,
        area.width() + 6.0,
        area.height() + 6.0,
    );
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
