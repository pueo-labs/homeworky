//! Decides which printed question each place to write belongs to.
//!
//! The rule is strict on purpose: an answer in the wrong box is far worse than one on an answer
//! page. A place belongs to a question only when the print around it says so and nothing near it
//! says otherwise. Everything else is [`Spot::Other`] or [`Spot::Unclear`].

use super::layout::{Line, PageLayout, Rect};
use super::matching::{
    self, Header, Label, compact, header_label, is_answer_word, is_foreign, is_other_person,
    question_label, same_question, strip_letter,
};

/// Widest gap between a question and a box on the same row.
const ROW_GAP: f64 = 200.0;
/// Widest gap between a question and a box below it.
const DROP: f64 = 60.0;
/// How near a printed text has to be to say something about a place.
const NEAR: f64 = 40.0;
/// Questions whose left edges are this far apart are in different columns.
const COLUMN: f64 = 100.0;
const MAX_CHAIN: usize = 12;

/// One place to write on a line.
#[derive(Clone, Copy, Debug)]
pub(super) struct Blank {
    pub(super) x0: f64,
    pub(super) x1: f64,
    /// Baseline for the answer.
    pub(super) y: f64,
    pub(super) size: f64,
    /// Nothing else is printed on this row.
    pub(super) alone: bool,
}

/// A blank, an empty box or a form field on a page.
#[derive(Clone, Debug)]
pub(super) struct Slot {
    pub(super) rect: Rect,
    /// A checkbox or radio button.
    pub(super) button: bool,
    /// Writing lines of a slot without a form field.
    pub(super) rows: Vec<Blank>,
}

/// A piece of printed text between blanks, boxes and wide gaps.
#[derive(Clone, Debug)]
struct Seg {
    text: String,
    x0: f64,
    x1: f64,
    y: f64,
    size: f64,
    /// Index of the printed line it is part of.
    line: usize,
    anchor: Option<usize>,
    /// The question whose text it is.
    owner: Option<usize>,
}

impl Seg {
    fn rect(&self) -> Rect {
        Rect::new(
            self.x0,
            self.y - self.size * 0.22,
            self.x1,
            self.y + self.size * 0.75,
        )
    }

    fn on_row(&self, area: &Rect) -> bool {
        self.y + self.size * 0.5 > area.y0 && self.y > area.y0 - 4.0 && self.y < area.y1
    }
}

/// A numbered question found on a page.
#[derive(Clone, Debug)]
pub(super) struct Anchor {
    pub(super) page: usize,
    pub(super) number: u32,
    pub(super) part: Option<char>,
    text: String,
    pub(super) x0: f64,
    pub(super) y: f64,
    /// Baseline and size of the last printed line of the question.
    pub(super) end: (f64, f64),
}

/// What the print next to a place calls it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Key {
    pub(super) text: String,
    /// The place takes only the part of an answer that has this label.
    pub(super) strict: bool,
}

/// What a place is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Spot {
    Question {
        anchor: usize,
        key: Option<Key>,
    },
    /// Something that is not an answer, such as a score or a teacher's comment.
    Other,
    Unclear,
}

/// Which side of its blank a question number is printed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Numbers {
    BeforeBlank,
    AfterBlank,
    Mixed,
}

struct PageMap {
    segs: Vec<Seg>,
    slots: Vec<Slot>,
    numbers: Numbers,
}

/// Checkboxes or radio buttons side by side, with the text printed for each.
#[derive(Clone, Debug)]
pub(super) struct Run {
    pub(super) slots: Vec<usize>,
    /// `None` when the side the labels are on cannot be told.
    pub(super) labels: Option<Vec<String>>,
    /// Whether labels come before their buttons.
    pub(super) before: bool,
    pub(super) owner: Option<usize>,
}

/// Everything known about what belongs to which question.
pub(super) struct Map {
    pages: Vec<Option<PageMap>>,
    pub(super) anchors: Vec<Anchor>,
    /// For each answer, its printed question.
    pub(super) matched: Vec<Option<usize>>,
}

impl Map {
    /// Reads the sheet. `slots` holds the places to write for each page.
    pub(super) fn new(
        layouts: &[Option<PageLayout>],
        slots: Vec<Vec<Slot>>,
        prompts: &[String],
    ) -> Self {
        let mut map = Self {
            pages: Vec::new(),
            anchors: Vec::new(),
            matched: Vec::new(),
        };
        for (page, (layout, slots)) in layouts.iter().zip(slots).enumerate() {
            let Some(layout) = layout.as_ref().filter(|l| l.reliable) else {
                map.pages.push(None);
                continue;
            };
            let mut segs = segments(layout, &slots);
            map.anchors
                .extend(find_anchors(page, &mut segs, map.anchors.len()));
            map.pages.push(Some(PageMap {
                segs,
                slots,
                numbers: Numbers::BeforeBlank,
            }));
        }
        map.matched = match_anchors(&map.anchors, prompts);
        for page in 0..map.pages.len() {
            map.own(page, prompts);
            let numbers = map.numbers(page);
            if let Some(p) = map.pages[page].as_mut() {
                p.numbers = numbers;
            }
        }
        map
    }

    pub(super) fn slots(&self, page: usize) -> &[Slot] {
        self.pages
            .get(page)
            .and_then(Option::as_ref)
            .map_or(&[], |p| p.slots.as_slice())
    }

    /// Whether the page prints any numbered question.
    pub(super) fn has_questions(&self, page: usize) -> bool {
        self.anchors.iter().any(|a| a.page == page)
    }

    /// Whether the numbers on the page come before their blanks, as on most sheets.
    pub(super) fn numbers_come_first(&self, page: usize) -> bool {
        self.pages
            .get(page)
            .and_then(Option::as_ref)
            .is_some_and(|p| p.numbers == Numbers::BeforeBlank)
    }

    /// Left edge of the next column of questions, if there is one.
    pub(super) fn column_end(&self, anchor: usize) -> Option<f64> {
        let a = &self.anchors[anchor];
        self.anchors
            .iter()
            .filter(|b| b.page == a.page && b.x0 > a.x0 + COLUMN)
            .map(|b| b.x0)
            .reduce(f64::min)
    }

    /// Top of the next question below this one in its column.
    pub(super) fn next_below(&self, anchor: usize) -> Option<f64> {
        let a = &self.anchors[anchor];
        let right = self.column_end(anchor).unwrap_or(f64::INFINITY);
        self.anchors
            .iter()
            .filter(|b| b.page == a.page && b.y < a.y - 1.0)
            .filter(|b| b.x0 > a.x0 - COLUMN && b.x0 < right)
            .map(|b| b.y)
            .reduce(f64::max)
    }

    /// Gives every piece of text that is clearly part of a question to that question.
    fn own(&mut self, page: usize, prompts: &[String]) {
        for index in 0..self.anchors.len() {
            if self.anchors[index].page != page {
                continue;
            }
            let prompt = self
                .matched
                .iter()
                .position(|m| *m == Some(index))
                .map(|i| prompts[i].as_str());
            let right = self.column_end(index).unwrap_or(f64::INFINITY);
            let floor = self.next_below(index).unwrap_or(f64::NEG_INFINITY);
            let (x0, y) = (self.anchors[index].x0, self.anchors[index].y);
            let Some(map) = self.pages[page].as_mut() else {
                return;
            };
            let Some(first) = map.segs.iter().position(|s| s.anchor == Some(index)) else {
                continue;
            };
            map.segs[first].owner = Some(index);
            let line = map.segs[first].line;
            let mut row = (y, map.segs[first].size, map.segs[first].x0);
            let mut text = map.segs[first].text.clone();
            let mut row_end = map.segs[first].x1;
            for at in first + 1..map.segs.len() {
                let seg = &map.segs[at];
                if seg.x0 < x0 - 4.0 || seg.x0 >= right {
                    continue;
                }
                if (seg.y - y).abs() <= 3.0 {
                    if seg.anchor.is_some() {
                        break;
                    }
                    let same = seg.line == line || prompt.is_some_and(|p| in_prompt(p, &seg.text));
                    if same {
                        map.segs[at].owner = Some(index);
                        row_end = row_end.max(map.segs[at].x1);
                        text.clone_from(&map.segs[at].text);
                    }
                    continue;
                }
                if seg.y <= floor + 3.0 || seg.anchor.is_some() {
                    break;
                }
                let gap = row.0 - seg.y;
                let wrapped = gap <= seg.size * 1.6
                    && row_end - row.2 > 220.0
                    && !text.trim_end().ends_with(['.', '?', '!', ':'])
                    && !is_foreign(&seg.text)
                    && !seg.text.trim_end().ends_with(':');
                let printed = prompt.is_some_and(|p| in_prompt(p, &seg.text));
                let near = gap <= seg.size * 2.6 || gap < 3.0;
                if !(near && (printed || (prompt.is_some() && wrapped))) {
                    break;
                }
                if gap > 3.0 {
                    row = (seg.y, seg.size, seg.x0);
                    row_end = seg.x1;
                }
                row_end = row_end.max(seg.x1);
                text.clone_from(&seg.text);
                map.segs[at].owner = Some(index);
            }
            self.anchors[index].end = (row.0, row.1);
        }
    }

    /// Finds out on which side of the blanks the page prints its numbers.
    fn numbers(&self, page: usize) -> Numbers {
        let Some(map) = self.pages[page].as_ref() else {
            return Numbers::Mixed;
        };
        let here = || {
            self.anchors
                .iter()
                .enumerate()
                .filter(|(_, a)| a.page == page)
                .map(|(i, _)| i)
        };
        let mut contested = Vec::new();
        let mut others = false;
        let top = here().map(|i| self.anchors[i].y).fold(f64::MIN, f64::max);
        for index in 0..map.slots.len() {
            match map
                .right(index)
                .filter(|(s, gap)| s.anchor.is_some() && *gap < NEAR)
            {
                Some((seg, _)) => contested.push((index, seg.anchor)),
                None => others |= map.slots[index].rect.y0 < top,
            }
        }
        if contested.is_empty() {
            return Numbers::BeforeBlank;
        }
        if here().all(|i| contested.iter().any(|(_, a)| *a == Some(i))) {
            // Numbers after every blank, and no second set of places.
            return if others {
                Numbers::Mixed
            } else {
                Numbers::AfterBlank
            };
        }
        let fine = contested.iter().all(|(slot, _)| {
            let area = &map.slots[*slot].rect;
            let mut row: Vec<&Seg> = map
                .segs
                .iter()
                .filter(|s| s.anchor.is_some() && s.on_row(area))
                .collect();
            row.sort_by(|a, b| a.x0.total_cmp(&b.x0));
            let (Some(first), Some(last)) = (row.first(), row.last()) else {
                return false;
            };
            let same_row = |s: &&Slot| rows_match(&s.rect, area);
            let none_before = !map
                .slots
                .iter()
                .filter(same_row)
                .any(|s| s.rect.x1 <= first.x0 + 3.0);
            let one_after = map
                .slots
                .iter()
                .filter(same_row)
                .any(|s| s.rect.x0 >= last.x1 - 3.0);
            none_before && one_after
        });
        if fine {
            Numbers::BeforeBlank
        } else {
            Numbers::Mixed
        }
    }

    /// Whether a column of questions starts between `text_end` and `place`.
    fn column_between(&self, page: usize, text_end: f64, place: f64) -> bool {
        self.anchors
            .iter()
            .any(|a| a.page == page && a.x0 > text_end && a.x0 <= place + 4.0)
    }

    /// Decides what slot `index` on `page` is for.
    pub(super) fn locate(&self, page: usize, index: usize) -> Spot {
        self.pages
            .get(page)
            .and_then(Option::as_ref)
            .map_or(Spot::Unclear, |map| self.locate_in(map, page, index, 0))
    }

    fn locate_in(&self, map: &PageMap, page: usize, index: usize, depth: usize) -> Spot {
        let area = map.slots[index].rect;
        let inside = Rect::new(area.x0 + 2.0, area.y0 + 2.0, area.x1 - 2.0, area.y1 - 2.0);
        if depth > MAX_CHAIN || map.segs.iter().any(|s| s.rect().overlaps(&inside)) {
            return Spot::Unclear;
        }
        let right = map.right(index).filter(|(_, gap)| *gap < NEAR);
        let left = map
            .left(index)
            .filter(|(s, gap)| *gap <= ROW_GAP && !self.column_between(page, s.x1, area.x0));
        match map.numbers {
            Numbers::Mixed => return Spot::Unclear,
            Numbers::AfterBlank => {
                let Some(anchor) = right.and_then(|(s, _)| s.anchor) else {
                    return Spot::Unclear;
                };
                // Text before the blank has to belong to the column before it.
                return if left.is_none_or(|(s, _)| s.owner.is_some_and(|o| o != anchor)) {
                    Spot::Question { anchor, key: None }
                } else {
                    Spot::Unclear
                };
            }
            Numbers::BeforeBlank => {}
        }
        if let Some((seg, _)) = right
            && seg.anchor.is_none()
        {
            let next = map
                .next(index)
                .is_some_and(|n| n.rect.x0 >= seg.x1 - 3.0 && n.rect.x0 - seg.x1 < NEAR);
            let first_word = seg.text.split_whitespace().next().unwrap_or_default();
            let foreign = is_foreign(&seg.text) || seg.text.starts_with('/');
            // "Score:" in "____ Score: ____" is about the next blank. In "____ points Total:
            // ____" the first word is about this one.
            let for_next = next
                && seg.text.trim_end().ends_with(':')
                && !seg.text.starts_with('/')
                && (!is_foreign(first_word) || first_word.ends_with(':'));
            if foreign && !for_next {
                return if next { Spot::Unclear } else { Spot::Other };
            }
            if !for_next && seg.owner.is_none() {
                return Spot::Unclear;
            }
        }
        let Some((seg, gap)) = left else {
            return self.from_above(map, page, index, depth);
        };
        if gap > NEAR && map.column_heading(&area) {
            return Spot::Unclear;
        }
        if seg.owner.is_none() && is_answer_word(&seg.text) {
            // "Answer:" belongs to the question right above it.
            return match self.from_above(map, page, index, depth) {
                Spot::Question { anchor, .. } => Spot::Question { anchor, key: None },
                other => other,
            };
        }
        named(seg)
    }

    /// The question printed directly above a slot.
    fn from_above(&self, map: &PageMap, page: usize, index: usize, depth: usize) -> Spot {
        let area = map.slots[index].rect;
        let span = (area.x0 - 30.0, area.x1);
        let texts = map.row_above(area.y1, span);
        let text_y = texts.first().map_or(f64::INFINITY, |s| s.y);
        let between = map
            .slots
            .iter()
            .enumerate()
            .filter(|(i, s)| {
                *i != index
                    && s.rect.y0 >= area.y1 - 3.0
                    && s.rect.y0 < text_y - 1.0
                    && s.rect.x0 < span.1
                    && s.rect.x1 > span.0
            })
            .min_by(|(_, a), (_, b)| a.rect.y0.total_cmp(&b.rect.y0));
        if let Some((above, slot)) = between {
            // Two places with nothing printed between them: both or neither.
            return match self.locate_in(map, page, above, depth + 1) {
                Spot::Question { anchor, .. } if !slot.button => {
                    Spot::Question { anchor, key: None }
                }
                _ => Spot::Unclear,
            };
        }
        let Some(seg) = texts.first() else {
            return Spot::Unclear;
        };
        if texts.iter().any(|s| s.owner != seg.owner) {
            return Spot::Unclear;
        }
        let up = (seg.rect().y0 - area.y1).max(0.0);
        let down = map.gap_below(area.y0, span);
        if up > DROP || up >= down {
            return Spot::Unclear;
        }
        if let Some(anchor) = seg.owner {
            let start = self.anchors[anchor].x0;
            let crossed = self
                .anchors
                .iter()
                .any(|a| a.page == page && a.x0 > start + COLUMN && a.x0 <= area.x0 + 4.0);
            if crossed {
                return Spot::Unclear;
            }
        }
        named(seg)
    }

    /// Whether slot `index` is the place for the student's name or the date.
    pub(super) fn header(&self, page: usize, index: usize) -> Option<Header> {
        let map = self.pages.get(page)?.as_ref()?;
        let area = map.slots[index].rect;
        let first = self
            .anchors
            .iter()
            .filter(|a| a.page == page)
            .map(|a| a.y)
            .fold(f64::NEG_INFINITY, f64::max);
        if area.y0 <= first {
            return None;
        }
        let right = map.right(index).filter(|(_, gap)| *gap < NEAR * 2.0);
        let (label, header) = if let Some((seg, gap)) = map.left(index) {
            let header = plain_header(seg)?;
            let colon = seg.text.trim_end().ends_with(':');
            if gap > NEAR * 1.5 || !(colon || map.labels_come_first(&area)) {
                return None;
            }
            (seg, header)
        } else {
            let span = (area.x0 - 12.0, area.x1);
            let texts = map.row_above(area.y1, span);
            let [seg] = texts.as_slice() else {
                return None;
            };
            let up = (seg.rect().y0 - area.y1).max(0.0);
            if (seg.x0 - area.x0).abs() > 12.0
                || up > 14.0
                || up >= map.gap_below(area.y0, span) * 0.7
            {
                return None;
            }
            (*seg, plain_header(seg)?)
        };
        // Text after the blank must be the label of the next blank.
        if let Some((after, _)) = right
            && (map.next(index).is_none_or(|n| n.rect.x0 < after.x1 - 3.0)
                || after.text.starts_with('('))
        {
            return None;
        }
        let span = (label.x0.min(area.x0), area.x1);
        let note_below = map.segs.iter().any(|s| {
            s.x0 < span.1
                && s.x1 > span.0
                && s.y < area.y0
                && area.y0 - s.rect().y1 < 14.0
                && (s.text.starts_with('(') || is_other_person(&s.text))
        });
        let heading = map
            .segs
            .iter()
            .any(|s| s.y > label.y + 3.0 && s.y - label.y < 45.0 && is_other_person(&s.text));
        (!note_below && !heading).then_some(header)
    }

    /// Text printed next to a slot that has no numbered question: left of it or above it.
    pub(super) fn nearby_text(&self, page: usize, index: usize) -> Option<String> {
        let map = self.pages.get(page)?.as_ref()?;
        let area = map.slots[index].rect;
        if let Some((seg, _)) = map.left(index).filter(|(_, gap)| *gap <= ROW_GAP) {
            return Some(seg.text.clone());
        }
        map.row_above(area.y1, (area.x0 - 30.0, area.x1))
            .first()
            .filter(|s| s.rect().y0 - area.y1 < DROP)
            .map(|s| s.text.clone())
    }

    /// Groups the buttons of a page into rows and finds each button's label.
    pub(super) fn runs(&self, page: usize) -> Vec<Run> {
        let Some(map) = self.pages.get(page).and_then(Option::as_ref) else {
            return Vec::new();
        };
        let mut buttons: Vec<usize> = (0..map.slots.len())
            .filter(|i| map.slots[*i].button)
            .collect();
        buttons.sort_by(|a, b| {
            let (a, b) = (&map.slots[*a].rect, &map.slots[*b].rect);
            b.y0.total_cmp(&a.y0).then(a.x0.total_cmp(&b.x0))
        });
        let mut rows: Vec<Vec<usize>> = Vec::new();
        for button in buttons {
            match rows.last_mut() {
                Some(row) if rows_match(&map.slots[row[0]].rect, &map.slots[button].rect) => {
                    row.push(button);
                }
                _ => rows.push(vec![button]),
            }
        }
        let mut runs: Vec<Run> = Vec::new();
        // For each piece of text used as a label, its run.
        let mut used: Vec<(usize, usize)> = Vec::new();
        for mut row in rows {
            row.sort_by(|a, b| map.slots[*a].rect.x0.total_cmp(&map.slots[*b].rect.x0));
            let mut groups: Vec<Vec<usize>> = Vec::new();
            for button in row {
                let joined = groups.last().is_some_and(|g| {
                    let last = g[g.len() - 1];
                    map.neighbor(button, false) == Some(last)
                        && self.column(page, &map.slots[last].rect)
                            == self.column(page, &map.slots[button].rect)
                        && !map
                            .between(last, button)
                            .iter()
                            .any(|s| map.segs[*s].anchor.is_some())
                });
                match groups.last_mut() {
                    Some(group) if joined => group.push(button),
                    _ => groups.push(vec![button]),
                }
            }
            for group in groups {
                let run = self.run(map, page, group, &runs, &mut used);
                runs.push(run);
            }
        }
        runs
    }

    /// Number of question columns that start left of `area`.
    fn column(&self, page: usize, area: &Rect) -> usize {
        let mut starts: Vec<f64> = self
            .anchors
            .iter()
            .filter(|a| a.page == page)
            .map(|a| a.x0)
            .collect();
        starts.sort_by(f64::total_cmp);
        let mut count = 0;
        let mut last = f64::NEG_INFINITY;
        for start in starts {
            if start - last > COLUMN && start <= area.x0 + 4.0 {
                count += 1;
                last = start;
            }
        }
        count
    }

    fn run(
        &self,
        map: &PageMap,
        page: usize,
        slots: Vec<usize>,
        earlier: &[Run],
        used: &mut Vec<(usize, usize)>,
    ) -> Run {
        let (first, last) = (slots[0], slots[slots.len() - 1]);
        let (from, to) = (map.slots[first].rect, map.slots[last].rect);
        let column = self.column(page, &from);
        let lead = map.left_index(first).filter(|(s, gap)| {
            let seg = &map.segs[*s];
            let nearer = map
                .neighbor(first, false)
                .is_none_or(|p| seg.x0 - map.slots[p].rect.x1 > *gap);
            nearer && *gap < ROW_GAP && !self.column_between(page, seg.x1, from.x0)
        });
        let trail = map.right_index(last).filter(|(s, gap)| {
            let seg = &map.segs[*s];
            let nearer = map
                .neighbor(last, true)
                .is_none_or(|n| map.slots[n].rect.x0 - seg.x1 > *gap);
            let here = Rect::new(seg.x0, seg.y, seg.x1, seg.y);
            nearer && *gap < ROW_GAP && seg.anchor.is_none() && self.column(page, &here) == column
        });
        let lead_label = lead.and_then(|(s, _)| {
            let seg = &map.segs[s];
            let text = body(seg);
            let text = if seg.owner.is_some() {
                last_sentence(text).0
            } else {
                text
            };
            let text = text.trim();
            (!text.is_empty() && !(seg.owner.is_some() && text.ends_with(':')))
                .then(|| text.to_owned())
        });
        let trail_label = trail.map(|(s, _)| map.segs[s].text.clone());
        let middle: Vec<(Vec<usize>, String)> = slots
            .windows(2)
            .map(|pair| {
                let segs = map.between(pair[0], pair[1]);
                let text: Vec<&str> = segs.iter().map(|s| map.segs[*s].text.as_str()).collect();
                let text = text.join(" ");
                (segs, text)
            })
            .collect();
        let full = middle.iter().all(|(_, t)| !t.is_empty());
        let texts = || middle.iter().map(|(_, t)| t.clone());
        let before = lead_label.is_some();
        let labels = match (lead_label, trail_label) {
            (None, Some(after)) if full => Some(texts().chain([after]).collect::<Vec<_>>()),
            (Some(ahead), None) if full => Some(std::iter::once(ahead).chain(texts()).collect()),
            (None, None) if slots.len() == 1 => Some(vec![String::new()]),
            _ => None,
        };
        let mut owner = lead.and_then(|(s, _)| {
            let seg = &map.segs[s];
            strip_letter(body(seg)).0.map_or(seg.owner, |_| None)
        });
        if owner.is_none() && lead.is_none_or(|(s, _)| map.segs[s].owner.is_none()) {
            let span = (
                lead.map_or(from.x0, |(s, _)| map.segs[s].x0) - 30.0,
                trail.map_or(to.x1, |(s, _)| map.segs[s].x1),
            );
            owner = self.run_owner(map, &from, span, earlier, used);
        }
        let number = earlier.len();
        used.extend(
            middle
                .iter()
                .flat_map(|(s, _)| s.iter().copied())
                .chain(lead.map(|(s, _)| s))
                .chain(trail.map(|(s, _)| s))
                .map(|s| (s, number)),
        );
        Run {
            slots,
            labels,
            before,
            owner,
        }
    }

    /// The question above a row of buttons, or the one the row above it belongs to.
    fn run_owner(
        &self,
        map: &PageMap,
        first: &Rect,
        span: (f64, f64),
        earlier: &[Run],
        used: &[(usize, usize)],
    ) -> Option<usize> {
        let top = first.y1.max(first.y0 + 8.0);
        let above = map.row_above_index(top, span);
        let run_of = |seg: usize| used.iter().find(|(s, _)| *s == seg).map(|(_, r)| *r);
        let seg = &map.segs[*above.first()?];
        if let Some(run) = above.iter().find_map(|s| run_of(*s)) {
            let run = &earlier[run];
            let start = &map.slots[run.slots[0]].rect;
            let next = (start.x0 - first.x0).abs() < 8.0 && start.y0 - first.y0 <= 34.0;
            return run.owner.filter(|_| next);
        }
        if above.iter().any(|s| map.segs[*s].owner != seg.owner) || is_foreign(&seg.text) {
            return None;
        }
        if strip_letter(body(seg)).0.is_some() && seg.anchor.is_none() {
            return None;
        }
        let up = (seg.rect().y0 - top).max(0.0);
        let beside_button = |s: &Seg| map.slots.iter().any(|b| b.button && s.on_row(&b.rect));
        let down = map
            .segs
            .iter()
            .filter(|s| s.y < first.y0 && s.x0 < span.1 && s.x1 > span.0 && !beside_button(s))
            .map(|s| first.y0 - s.rect().y1)
            .fold(f64::INFINITY, f64::min);
        seg.owner.filter(|_| up <= DROP && up < down)
    }
}

impl PageMap {
    fn neighbor(&self, index: usize, after: bool) -> Option<usize> {
        let area = &self.slots[index].rect;
        let row = self
            .slots
            .iter()
            .enumerate()
            .filter(|(i, s)| *i != index && rows_match(&s.rect, area));
        if after {
            row.filter(|(_, s)| s.rect.x0 >= area.x1 - 3.0)
                .min_by(|(_, a), (_, b)| a.rect.x0.total_cmp(&b.rect.x0))
                .map(|(i, _)| i)
        } else {
            row.filter(|(_, s)| s.rect.x1 <= area.x0 + 3.0)
                .max_by(|(_, a), (_, b)| a.rect.x1.total_cmp(&b.rect.x1))
                .map(|(i, _)| i)
        }
    }

    fn next(&self, index: usize) -> Option<&Slot> {
        self.neighbor(index, true).map(|i| &self.slots[i])
    }

    /// The nearest text left of a slot, not reaching past another slot, and its distance.
    fn left_index(&self, index: usize) -> Option<(usize, f64)> {
        let area = &self.slots[index].rect;
        let stop = self
            .neighbor(index, false)
            .map_or(f64::NEG_INFINITY, |i| self.slots[i].rect.x1 - 3.0);
        self.segs
            .iter()
            .enumerate()
            .filter(|(_, s)| s.on_row(area) && s.x1 <= area.x0 + 3.0 && s.x0 >= stop)
            .max_by(|(_, a), (_, b)| a.x1.total_cmp(&b.x1))
            .map(|(i, s)| (i, area.x0 - s.x1))
    }

    fn right_index(&self, index: usize) -> Option<(usize, f64)> {
        let area = &self.slots[index].rect;
        let stop = self
            .neighbor(index, true)
            .map_or(f64::INFINITY, |i| self.slots[i].rect.x0 + 3.0);
        self.segs
            .iter()
            .enumerate()
            .filter(|(_, s)| s.on_row(area) && s.x0 >= area.x1 - 3.0 && s.x1 <= stop)
            .min_by(|(_, a), (_, b)| a.x0.total_cmp(&b.x0))
            .map(|(i, s)| (i, s.x0 - area.x1))
    }

    fn left(&self, index: usize) -> Option<(&Seg, f64)> {
        self.left_index(index).map(|(i, gap)| (&self.segs[i], gap))
    }

    fn right(&self, index: usize) -> Option<(&Seg, f64)> {
        self.right_index(index).map(|(i, gap)| (&self.segs[i], gap))
    }

    /// Text between two slots of a row, left to right.
    fn between(&self, a: usize, b: usize) -> Vec<usize> {
        let (a, b) = (&self.slots[a].rect, &self.slots[b].rect);
        let mut found: Vec<usize> = (0..self.segs.len())
            .filter(|i| {
                let s = &self.segs[*i];
                s.on_row(a) && s.x0 >= a.x1 - 3.0 && s.x1 <= b.x0 + 3.0
            })
            .collect();
        found.sort_by(|x, y| self.segs[*x].x0.total_cmp(&self.segs[*y].x0));
        found
    }

    /// The pieces of text on the nearest printed row above `y` within `span`.
    fn row_above_index(&self, y: f64, span: (f64, f64)) -> Vec<usize> {
        let above = |s: &Seg| s.y > y - 4.0 && s.x0 < span.1 && s.x1 > span.0;
        let Some(nearest) = self
            .segs
            .iter()
            .filter(|s| above(s))
            .map(|s| s.y)
            .reduce(f64::min)
        else {
            return Vec::new();
        };
        (0..self.segs.len())
            .filter(|i| above(&self.segs[*i]) && self.segs[*i].y - nearest < 3.0)
            .collect()
    }

    fn row_above(&self, y: f64, span: (f64, f64)) -> Vec<&Seg> {
        self.row_above_index(y, span)
            .into_iter()
            .map(|i| &self.segs[i])
            .collect()
    }

    /// Distance from `y` down to the next text within `span`.
    fn gap_below(&self, y: f64, span: (f64, f64)) -> f64 {
        self.segs
            .iter()
            .filter(|s| s.y < y && s.x0 < span.1 && s.x1 > span.0)
            .map(|s| y - s.rect().y1)
            .fold(f64::INFINITY, f64::min)
    }

    /// Whether a narrow heading such as "Points" stands over the column of `area`.
    fn column_heading(&self, area: &Rect) -> bool {
        self.segs
            .iter()
            .filter(|s| s.y > area.y1 && s.x0 >= area.x0 - 20.0 && s.x1 <= area.x1 + 40.0)
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .is_some_and(|s| s.owner.is_none() && !is_answer_word(&s.text))
    }

    /// Whether the row of `area` starts with text and ends with a blank.
    fn labels_come_first(&self, area: &Rect) -> bool {
        let texts = || self.segs.iter().filter(|s| s.on_row(area));
        let slots = || self.slots.iter().filter(|s| rows_match(&s.rect, area));
        let first_text = texts().map(|s| s.x0).fold(f64::INFINITY, f64::min);
        let first_slot = slots().map(|s| s.rect.x0).fold(f64::INFINITY, f64::min);
        let last_text = texts().map(|s| s.x0).fold(f64::NEG_INFINITY, f64::max);
        let last_slot = slots().map(|s| s.rect.x0).fold(f64::NEG_INFINITY, f64::max);
        first_text < first_slot && last_text < last_slot
    }
}

fn plain_header(seg: &Seg) -> Option<Header> {
    (seg.anchor.is_none()
        && seg.owner.is_none()
        && !seg.text.contains(|c: char| c.is_ascii_digit()))
    .then(|| header_label(&seg.text))?
}

fn rows_match(a: &Rect, b: &Rect) -> bool {
    let shared = a.y1.min(b.y1) - a.y0.max(b.y0);
    shared > a.height().min(b.height()) * 0.5
}

/// A piece of text without its question number.
fn body(seg: &Seg) -> &str {
    match seg.anchor.and(question_label(&seg.text)) {
        Some(label) => &seg.text[label.at..],
        None => &seg.text,
    }
}

/// The text after the last finished sentence, and whether there was one.
fn last_sentence(text: &str) -> (&str, bool) {
    let text = text.trim();
    let mut cut = None;
    let mut chars = text.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        if matches!(ch, '.' | '?' | '!') && chars.peek().is_none_or(|(_, n)| n.is_whitespace()) {
            cut = Some(at + ch.len_utf8());
        }
    }
    cut.map_or((text, false), |at| (text[at..].trim(), true))
}

/// What the text next to a place says the place is for.
fn named(seg: &Seg) -> Spot {
    let question = |key| {
        seg.owner
            .map_or(Spot::Unclear, |anchor| Spot::Question { anchor, key })
    };
    let first = seg.anchor.is_some();
    let whole = body(seg).trim();
    let (tail, finished) = last_sentence(whole);
    if is_foreign(tail) || (!first && is_foreign(whole)) {
        return Spot::Other;
    }
    if let Some(letter) = strip_letter(whole).0.or(strip_letter(tail).0) {
        return question(Some(Key {
            text: letter.to_string(),
            strict: true,
        }));
    }
    if tail.is_empty() || is_answer_word(tail) {
        return question(None);
    }
    let words = tail.split_whitespace().count();
    if let Some(formula) = tail.strip_suffix('=') {
        let name = formula.split_whitespace().last().unwrap_or_default();
        let variable = name.chars().count() <= 3 && name.chars().all(char::is_alphabetic);
        return question((variable && !name.is_empty()).then(|| Key {
            text: compact(name),
            strict: false,
        }));
    }
    if let Some(name) = tail.strip_suffix(':') {
        return question((words <= 3).then(|| Key {
            text: compact(name),
            strict: finished || !first,
        }));
    }
    question(((finished || !first) && words <= 3).then(|| Key {
        text: compact(tail),
        strict: true,
    }))
}

/// Whether `text` is printed in `prompt`. Short texts have to match whole words.
fn in_prompt(prompt: &str, text: &str) -> bool {
    let wanted = compact(text);
    if wanted.chars().count() >= 6 {
        return compact(prompt).contains(&wanted);
    }
    let words = |t: &str| {
        let plain = t.replace('_', " ").to_lowercase();
        format!(
            " {} ",
            plain.split_whitespace().collect::<Vec<_>>().join(" ")
        )
    };
    !wanted.is_empty() && words(prompt).contains(&words(text))
}

/// Cuts the printed lines at blanks and boxes.
fn segments(layout: &PageLayout, slots: &[Slot]) -> Vec<Seg> {
    let mut segs = Vec::new();
    for (index, line) in layout.lines.iter().enumerate() {
        let row: Vec<&Rect> = slots
            .iter()
            .map(|s| &s.rect)
            .filter(|r| line.y + line.size * 0.5 > r.y0 && line.y > r.y0 - 4.0 && line.y < r.y1)
            .collect();
        cut_line(line, index, &row, &mut segs);
    }
    segs
}

fn cut_line(line: &Line, index: usize, row: &[&Rect], segs: &mut Vec<Seg>) {
    let mut open: Option<Seg> = None;
    let marks = |from: usize| {
        line.cells[from..]
            .iter()
            .take_while(|c| !c.text.is_empty() && c.text.chars().all(|ch| ch == '_'))
            .count()
    };
    let mut at = 0;
    while at < line.cells.len() {
        let run = marks(at);
        if run >= 3 || (run > 0 && line.cells[at + run - 1].x1 - line.cells[at].x0 >= 20.0) {
            segs.extend(open.take());
            at += run;
            continue;
        }
        let cell = &line.cells[at];
        at += 1;
        if cell.text.trim().is_empty() {
            if let Some(seg) = open.as_mut() {
                seg.text.push(' ');
            }
            continue;
        }
        let split = open.as_ref().is_some_and(|seg| {
            row.iter()
                .any(|r| r.x0 >= seg.x1 - 3.0 && r.x1 <= cell.x0 + 3.0)
        });
        if split {
            segs.extend(open.take());
        }
        let seg = open.get_or_insert_with(|| Seg {
            text: String::new(),
            x0: cell.x0,
            x1: cell.x1,
            y: line.y,
            size: line.size,
            line: index,
            anchor: None,
            owner: None,
        });
        seg.text.push_str(&cell.text);
        seg.x1 = cell.x1;
    }
    segs.extend(open);
}

/// Finds every numbered piece of text on a page.
fn find_anchors(page: usize, segs: &mut [Seg], offset: usize) -> Vec<Anchor> {
    let mut anchors: Vec<Anchor> = Vec::new();
    for index in 0..segs.len() {
        let Some(Label { number, part, at }) = question_label(&segs[index].text) else {
            continue;
        };
        let (line, y, size) = (segs[index].line, segs[index].y, segs[index].size);
        let mut text = segs[index].text[at..].to_owned();
        for next in &segs[index + 1..] {
            // A number set apart from its question by a tab is a line of its own.
            let tabbed = text.trim().is_empty() && (next.y - y).abs() < size * 0.3;
            if (next.line != line && !tabbed) || question_label(&next.text).is_some() {
                break;
            }
            text.push_str(&next.text);
        }
        segs[index].anchor = Some(offset + anchors.len());
        anchors.push(Anchor {
            page,
            number,
            part,
            text: compact(&text),
            x0: segs[index].x0,
            y,
            end: (y, size),
        });
    }
    anchors
}

/// Finds the printed question for each answer's prompt. Unclear matches give `None`.
fn match_anchors(anchors: &[Anchor], prompts: &[String]) -> Vec<Option<usize>> {
    let wanted: Vec<(Option<u32>, String)> = prompts
        .iter()
        .map(|prompt| {
            let first = prompt.lines().next().unwrap_or_default();
            let label = question_label(first);
            let at = label.as_ref().map_or(0, |l| l.at);
            (label.map(|l| l.number), compact(&first[at..]))
        })
        .collect();
    let mut found: Vec<Option<usize>> = (0..prompts.len())
        .map(|index| {
            let (number, text) = &wanted[index];
            if text.is_empty() {
                return None;
            }
            let fits = |a: &Anchor| number.is_none_or(|n| n == a.number);
            let hits = |exact: bool| -> Vec<usize> {
                (0..anchors.len())
                    .filter(|i| {
                        let a = &anchors[*i];
                        if exact {
                            return fits(a) && a.text == *text;
                        }
                        let short = a.text.chars().count().min(text.chars().count());
                        let sure = short >= 10
                            || number.is_some()
                            || usize::try_from(a.number) == Ok(index + 1);
                        fits(a) && sure && same_question(&a.text, text)
                    })
                    .collect()
            };
            let mut all = hits(true);
            if all.is_empty() {
                all = hits(false);
            }
            if let [only] = all.as_slice() {
                return Some(*only);
            }
            // The same question several times: only a full set in order is clear.
            let twins: Vec<usize> = (0..wanted.len())
                .filter(|i| wanted[*i] == wanted[index])
                .collect();
            let ordered = all
                .windows(2)
                .all(|w| anchors[w[0]].number < anchors[w[1]].number);
            (twins.len() == all.len() && ordered)
                .then(|| twins.iter().position(|i| *i == index).map(|k| all[k]))?
        })
        .collect();
    // Two answers can never share one question.
    let taken = found.clone();
    for slot in &mut found {
        if slot.is_some() && taken.iter().filter(|t| *t == slot).count() > 1 {
            *slot = None;
        }
    }
    found
}

/// Whether a field's own name and description fit the question printed at it.
pub(super) fn names_agree(
    name: &str,
    tooltip: &str,
    anchor: &Anchor,
    prompts: &[String],
    answer: Option<usize>,
) -> bool {
    if let Some((number, part)) = matching::number_in_name(name)
        && (number != anchor.number || (anchor.part.is_some() && part != anchor.part))
    {
        return false;
    }
    if let Some(label) = question_label(tooltip)
        && label.number != anchor.number
    {
        return false;
    }
    if header_label(tooltip).is_some() || matching::looks_like_header(name) {
        return false;
    }
    let at = question_label(tooltip).map_or(0, |l| l.at);
    let tip = compact(&tooltip[at..]);
    !prompts.iter().enumerate().any(|(i, prompt)| {
        let first = prompt.lines().next().unwrap_or_default();
        let at = question_label(first).map_or(0, |l| l.at);
        Some(i) != answer && !tip.is_empty() && compact(&first[at..]) == tip
    })
}
