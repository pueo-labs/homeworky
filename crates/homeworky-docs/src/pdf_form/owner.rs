//! Decides which printed question each place to write belongs to.
//!
//! The rule is strict on purpose: an answer in the wrong box is far worse than one on an answer
//! page. A place belongs to a question only when the print around it says so and nothing near it
//! says otherwise. Everything else is [`Spot::Other`] or [`Spot::Unclear`].

use std::collections::BTreeSet;

use super::layout::{Budget, Line, PageLayout, Rect};
use super::matching::{
    self, Header, Label, asks_for_marks, compact, header_label, is_about_a_life, is_answer_word,
    is_foreign, is_header_word, is_other_person, is_score_note, question_label, same_question,
    strip_letter,
};

mod settle;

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
    /// An outline drawn on the page, which could also be part of a figure.
    pub(super) outline: bool,
    /// A line or outline, and not printed characters such as `____`.
    pub(super) drawn: bool,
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
    /// Text that is neither a question nor the label of a place.
    headings: Vec<usize>,
    /// For each piece of text, whether it is on the row of a button.
    at_button: Vec<bool>,
    /// For each place, the question above it when every question has its own "Answer:" line.
    answer_lines: Vec<Option<usize>>,
    /// What each place is for. Worked out once, as every answer looks at all of them.
    found: Vec<(Spot, Option<Header>)>,
    /// Whether the questions leave clear empty space for their answers.
    space: bool,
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
    /// Questions whose place may be on the next page.
    cut_off: BTreeSet<usize>,
}

impl Map {
    /// Reads the sheet. `slots` holds the places to write for each page.
    pub(super) fn new(
        layouts: &[Option<PageLayout>],
        slots: Vec<Vec<Slot>>,
        prompts: &[String],
        budget: &Budget,
    ) -> Self {
        let mut map = Self {
            pages: Vec::new(),
            anchors: Vec::new(),
            matched: Vec::new(),
            cut_off: BTreeSet::new(),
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
                headings: Vec::new(),
                at_button: Vec::new(),
                answer_lines: Vec::new(),
                found: Vec::new(),
                space: false,
            }));
        }
        map.matched = match_anchors(&map.anchors, prompts);
        for page in 0..map.pages.len() {
            map.own(page, prompts);
            let numbers = map.numbers(page);
            if let Some(p) = map.pages[page].as_mut() {
                p.numbers = numbers;
                p.note_texts();
            }
            let lines = map.pages[page].as_ref().map(|p| map.answer_lines(p, page));
            if let (Some(p), Some(lines)) = (map.pages[page].as_mut(), lines) {
                p.answer_lines = lines;
            }
            let found = map.pages[page].as_ref().map(|p| {
                let all = 0..p.slots.len();
                let what = |i| (map.locate_in(p, page, i, 0), map.header_in(p, page, i));
                // The caller refuses the file once the budget is spent.
                all.take_while(|_| !budget.is_spent()).map(what).collect()
            });
            if let (Some(p), Some(found)) = (map.pages[page].as_mut(), found) {
                p.found = found;
            }
            map.check_boxes(page);
        }
        map
    }

    /// Takes back boxes that can be read in two ways over the whole page. When the first one has
    /// no label and stands above the first question, every box may belong to the question below
    /// it. Boxes in front of the numbers may be for points.
    fn check_boxes(&mut self, page: usize) {
        let Some(map) = self.pages[page].as_ref() else {
            return;
        };
        if map.found.len() != map.slots.len() || !self.has_questions(page) {
            return;
        }
        if map.numbers == Numbers::AfterBlank && self.has_margin_column(map, page) {
            self.take_back(page, |_| true);
            return;
        }
        if !self.unlabeled_start(map, page) {
            return;
        }
        let below: Vec<usize> = (0..map.slots.len())
            .filter(|i| map.left(*i).is_none() && !map.slots[*i].button)
            .collect();
        if let Some(map) = self.pages[page].as_mut() {
            for index in below {
                map.found[index].0 = Spot::Unclear;
            }
        }
    }

    /// Printed questions that no answer belongs to.
    pub(super) fn unanswered(&self, prompts: &[String]) -> Vec<usize> {
        let answered = |i: usize| self.matched.contains(&Some(i));
        let has_place = |i: usize| {
            let page = self.pages[self.anchors[i].page].as_ref();
            page.is_some_and(|p| {
                let mut spots = p.found.iter().map(|(spot, _)| spot);
                spots.any(|s| matches!(s, Spot::Question { anchor, .. } if *anchor == i))
            })
        };
        let inner: Vec<bool> = (0..self.anchors.len()).map(|i| self.is_inner(i)).collect();
        let run_together = |a: &Anchor| prompts.iter().any(|p| is_inside(a, p));
        // An answer that fits no printed question is probably for the one with its number.
        let may_be = |a: &Anchor| {
            let index = usize::try_from(a.number);
            !run_together(a)
                && index
                    .ok()
                    .and_then(|n| self.matched.get(n.checked_sub(1)?))
                    .is_some_and(Option::is_none)
        };
        (0..self.anchors.len())
            .filter(|i| {
                let a = &self.anchors[*i];
                let missed = has_place(*i) || run_together(a);
                let part = !missed
                    && prompts
                        .iter()
                        .any(|p| a.text.chars().count() >= 4 && compact(p).contains(&a.text));
                // The steps of an instruction, before questions with the same numbers.
                let step = !has_place(*i)
                    && self.matched.iter().flatten().any(|m| {
                        let b = &self.anchors[*m];
                        b.number == a.number && b.part == a.part
                    });
                let named = missed || a.text.chars().any(char::is_alphanumeric);
                !answered(*i) && named && !inner[*i] && !part && !step && !may_be(a)
            })
            .collect()
    }

    /// Whether the prompt of an answer also holds the next printed questions, so that nobody can
    /// tell which of them the answer is for.
    pub(super) fn is_run_together(&self, prompt: &str) -> bool {
        let mut all = self.anchors.iter().enumerate();
        all.any(|(i, a)| is_inside(a, prompt) && !self.is_inner(i))
    }

    /// Whether an anchor is in a numbered list inside a question, such as choices (1) to (4).
    fn is_inner(&self, index: usize) -> bool {
        let own = &self.anchors[index];
        // The first number of a row speaks for the others on it.
        let row = self.anchors[..=index].iter();
        let row = row.filter(|b| b.page == own.page && (b.y - own.y).abs() < 3.0);
        let a = row.min_by(|b, c| b.x0.total_cmp(&c.x0)).unwrap_or(own);
        let mut before = self.anchors[..index].iter().rev();
        before
            .find(|b| b.page == a.page && b.x0 < a.x0 - 8.0 && b.x0 > a.x0 - COLUMN)
            .is_some_and(|b| b.y >= a.y)
    }

    /// Whether an instruction above a question asks for words to be marked or connected.
    pub(super) fn wants_marks(&self, anchor: usize) -> bool {
        self.instructions(anchor).any(asks_for_marks)
    }

    /// Whether an instruction above a question asks for a letter only, such as T or F.
    pub(super) fn wants_a_letter(&self, anchor: usize) -> bool {
        self.instructions(anchor).any(matching::asks_for_a_letter)
    }

    /// Whether an instruction above a question asks for reasons.
    pub(super) fn wants_reasons(&self, anchor: usize) -> bool {
        self.instructions(anchor).any(matching::asks_why)
    }

    fn instructions(&self, anchor: usize) -> impl Iterator<Item = &str> {
        let a = &self.anchors[anchor];
        let map = self.pages[a.page].as_ref();
        map.into_iter()
            .flat_map(|m| m.headings.iter().map(|i| &m.segs[*i]))
            .filter(|s| s.y > a.y)
            .map(|s| s.text.as_str())
    }

    /// Pairs each "Answer:" line with the question above it, when the questions and these lines
    /// take turns over the whole page and a question comes first.
    fn answer_lines(&self, map: &PageMap, page: usize) -> Vec<Option<usize>> {
        let mut lines = vec![None; map.slots.len()];
        // Column, height and either a question or a place.
        let mut order: Vec<(usize, f64, Result<usize, usize>)> = Vec::new();
        for (index, a) in self
            .anchors
            .iter()
            .enumerate()
            .filter(|(_, a)| a.page == page)
        {
            let at = Rect::new(a.x0, a.y, a.x0 + 1.0, a.y + 1.0);
            order.push((self.column(page, &at), a.y, Ok(index)));
        }
        for (index, slot) in map.slots.iter().enumerate() {
            let label = map.left(index).filter(|(s, gap)| {
                *gap < NEAR && s.anchor.is_none() && s.owner.is_none() && is_answer_word(&s.text)
            });
            if !slot.button
                && let Some((label, _)) = label
            {
                order.push((self.column(page, &slot.rect), label.y, Err(index)));
            }
        }
        order.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
        let pairs: Option<Vec<(usize, usize)>> = order
            .chunks(2)
            .map(|pair| match pair {
                [(a, above, Ok(question)), (b, below, Err(slot))] => {
                    (a == b && above - below > 3.0).then_some((*question, *slot))
                }
                _ => None,
            })
            .collect();
        for (question, slot) in pairs.unwrap_or_default() {
            lines[slot] = Some(question);
        }
        lines
    }

    /// The first printed line of a question, without its number.
    pub(super) fn question_text(&self, anchor: usize) -> String {
        let page = self.pages[self.anchors[anchor].page].as_ref();
        let seg = page.and_then(|p| p.segs.iter().find(|s| s.anchor == Some(anchor)));
        seg.map_or_else(String::new, |s| {
            let text = body(s).replace('_', "");
            text.trim().chars().take(60).collect()
        })
    }

    /// The nearest heading above a printed question, such as "Part B".
    pub(super) fn section_of(&self, anchor: usize) -> Option<String> {
        let a = &self.anchors[anchor];
        let title = |s: &&Seg| {
            s.text.split_whitespace().count() <= 6 && s.text.chars().any(char::is_alphabetic)
        };
        for page in (0..=a.page).rev() {
            let Some(map) = self.pages[page].as_ref() else {
                continue;
            };
            let above = map.headings.iter().map(|i| &map.segs[*i]).filter(title);
            let nearest = above
                .filter(|s| page < a.page || s.y > a.y + 1.0)
                .min_by(|a, b| a.y.total_cmp(&b.y));
            if let Some(seg) = nearest {
                return Some(
                    seg.text
                        .trim()
                        .trim_end_matches(':')
                        .chars()
                        .take(40)
                        .collect(),
                );
            }
        }
        None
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
            let mut row_line = line;
            let mut letters = 'a'..='h';
            let mut letter = letters.next();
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
                if seg.line == row_line {
                    row_end = row_end.max(seg.x1);
                    text.clone_from(&seg.text);
                    map.segs[at].owner = Some(index);
                    continue;
                }
                let wrapped = gap <= seg.size * 1.6
                    && row_end - row.2 > 220.0
                    && !text.trim_end().ends_with(['.', '?', '!', ':'])
                    && !is_foreign(&seg.text)
                    && !seg.text.trim_end().ends_with(':');
                let printed = prompt.is_some_and(|p| in_prompt(p, &seg.text));
                let near = gap <= seg.size * 2.6 || gap < 3.0;
                // Parts a), b), c) in order below a question belong to it.
                let part = strip_letter(&seg.text).0.filter(|l| Some(*l) == letter);
                let listed = prompt.is_some() && part.is_some() && gap <= seg.size * 4.0;
                if !(listed || (near && (printed || (prompt.is_some() && wrapped)))) {
                    break;
                }
                if part.is_some() {
                    letter = letters.next();
                }
                row_line = seg.line;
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
            .and_then(|map| map.found.get(index))
            .map_or(Spot::Unclear, |(spot, _)| spot.clone())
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
        // One box beside several questions could be for any of them.
        let beside = map.segs.iter().filter(|s| {
            s.anchor.is_some() && s.x1 <= area.x0 + 3.0 && s.y > area.y0 - 3.0 && s.y < area.y1
        });
        let start = left.map_or(f64::NEG_INFINITY, |(s, _)| s.x0 - COLUMN);
        if beside.filter(|s| s.x0 > start).count() > 1 {
            return Spot::Unclear;
        }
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
            // "We ____ (be) late." goes on after the word to change.
            let cue = seg.owner.is_some() && has_word_cue(&seg.text);
            let foreign = !cue && (is_foreign(&seg.text) || seg.text.starts_with('/'));
            // "Score:" in "____ Score: ____" is about the next blank. In "____ points Total:
            // ____" the first word is about this one.
            let for_next = next
                && seg.text.trim_end().ends_with(':')
                && !seg.text.starts_with('/')
                && (!is_foreign(first_word) || first_word.ends_with(':'));
            let in_sentence = seg.owner.is_some() && seg.text.split_whitespace().count() > 2;
            if is_score_note(&seg.text) {
                return Spot::Unclear;
            }
            if foreign && !for_next {
                return if next || in_sentence {
                    Spot::Unclear
                } else {
                    Spot::Other
                };
            }
            if !for_next && seg.owner.is_none() {
                return Spot::Unclear;
            }
        }
        let Some((seg, gap)) = left else {
            if map.follows_a_label(index) {
                return Spot::Unclear;
            }
            let start = self.anchors.iter().filter(|a| a.page == page);
            let start = start.map(|a| a.x0).fold(f64::INFINITY, f64::min);
            if map.foreign_heading(&area, start) {
                return Spot::Other;
            }
            return self.place_below(map, page, index, depth);
        };
        let question = seg.owner.map_or(seg.x0, |o| self.anchors[o].x0);
        if map.foreign_heading(&area, question) {
            return Spot::Other;
        }
        if map.column_heading(&area, gap <= NEAR) {
            return Spot::Unclear;
        }
        if seg.owner.is_none() && is_answer_word(&seg.text) {
            if let Some(anchor) = map.answer_lines.get(index).copied().flatten() {
                return Spot::Question { anchor, key: None };
            }
            // "Answer:" belongs to the question right above it.
            return match self.place_below(map, page, index, depth) {
                Spot::Question { anchor, .. } => Spot::Question { anchor, key: None },
                other => other,
            };
        }
        named(seg)
    }

    /// The question printed directly above a slot.
    fn place_below(&self, map: &PageMap, page: usize, index: usize, depth: usize) -> Spot {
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
            .min_by(|(_, a), (_, b)| {
                // Of two places side by side, the one right above this one counts.
                let aside = |s: &Slot| (s.rect.x0 - area.x0).abs();
                let level = a.rect.y0 - b.rect.y0;
                if level.abs() > 3.0 {
                    level.total_cmp(&0.0)
                } else {
                    aside(a).total_cmp(&aside(b))
                }
            });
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
        self.pages.get(page)?.as_ref()?.found.get(index)?.1
    }

    fn header_in(&self, map: &PageMap, page: usize, index: usize) -> Option<Header> {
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
        // "Name: ____ Date of Birth: ____" is about the person the sheet is about.
        let life = map.segs.iter().any(|s| {
            (s.y - label.y).abs() < 30.0 && s.anchor.is_none() && is_about_a_life(&s.text)
        });
        let heading = map
            .segs
            .iter()
            .any(|s| s.y > label.y + 3.0 && s.y - label.y < 45.0 && is_other_person(&s.text));
        (!note_below && !heading && !life && map.is_page_header(label)).then_some(header)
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
        map.label_stacks(&mut runs);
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
            let text = if seg.owner.is_some() && strip_letter(text).0.is_none() {
                last_sentence(text).0
            } else {
                text
            };
            let text = text.trim();
            (!text.is_empty() && (seg.owner.is_none() || !text.ends_with(':')))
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
            owner = run_owner(map, &from, span, earlier, used);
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
}

/// The question above a row of buttons, or the one the row above it belongs to.
fn run_owner(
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
    let down = map
        .segs
        .iter()
        .zip(&map.at_button)
        .filter(|(s, at_button)| s.y < first.y0 && s.x0 < span.1 && s.x1 > span.0 && !**at_button)
        .map(|(s, _)| first.y0 - s.rect().y1)
        .fold(f64::INFINITY, f64::min);
    seg.owner.filter(|_| up <= DROP && up < down)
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

    /// Whether `label` is in the header of the page: everything else on its row is a header label
    /// too, such as a class or a score, and only a title stands above it. In "Formula: ____
    /// Name: ____" the name is an answer.
    fn is_page_header(&self, label: &Seg) -> bool {
        let words = |text: &str| -> Vec<String> {
            text.split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
                .map(str::to_lowercase)
                .collect()
        };
        let own = words(&label.text);
        let place_of = |s: &Seg| {
            let near = |b: &&Slot| (-3.0..NEAR).contains(&(b.rect.x0 - s.x1));
            self.slots
                .iter()
                .filter(|b| s.on_row(&b.rect))
                .any(|b| near(&b))
        };
        // In "Name: ____", "Habitat: ____", one below the other, the name is an answer too.
        let company = self.segs.iter().any(|s| {
            (s.y - label.y).abs() < 3.0 && !std::ptr::eq(s, label) && is_header_word(&s.text)
        });
        let next = self
            .segs
            .iter()
            .filter(|s| s.y < label.y - 3.0)
            .max_by(|a, b| a.y.total_cmp(&b.y));
        let card = next.is_some_and(|s| {
            s.anchor.is_none() && s.owner.is_none() && place_of(s) && !is_header_word(&s.text)
        });
        if card && !company {
            return false;
        }
        self.segs.iter().all(|s| {
            if s.y < label.y - 3.0 || std::ptr::eq(s, label) {
                return true;
            }
            let has_place = place_of(s);
            let labels = has_place || s.text.contains(':');
            if labels {
                return is_header_word(&s.text);
            }
            // A task such as "Find the noun and the verb" asks for what the line below names.
            let task = s.y > label.y + 3.0
                && (words(&s.text).iter().any(|w| own.contains(w))
                    || (s.text.split_whitespace().count() > 3
                        && s.text.trim_end().ends_with(['.', '?', '!'])));
            !task
        })
    }

    /// Whether the row above ends in a label without a place, as in `____ Points:`, so that the
    /// label is for this place at the start of the next row.
    fn follows_a_label(&self, index: usize) -> bool {
        let area = &self.slots[index].rect;
        let above = |s: &&Seg| s.y > area.y1 - 4.0 && s.rect().y0 - area.y1 < DROP;
        let Some(y) = self.segs.iter().filter(above).map(|s| s.y).reduce(f64::min) else {
            return false;
        };
        let row = self.segs.iter().filter(|s| (s.y - y).abs() < 3.0);
        let last = row.max_by(|a, b| a.x1.total_cmp(&b.x1));
        last.is_some_and(|s| {
            let on_row = || self.slots.iter().filter(|b| s.on_row(&b.rect));
            on_row().next().is_some()
                && s.anchor.is_none()
                && !on_row().any(|b| b.rect.x0 >= s.x1 - 3.0)
                && s.text.chars().any(char::is_alphabetic)
                && s.text.trim_end().ends_with(':')
        })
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

    /// Finds labels printed below their buttons: a question, then a button, its label, the next
    /// button, its label and so on. The question right above the first button and the label
    /// right below the last one leave no other way to read it.
    fn label_stacks(&self, runs: &mut [Run]) {
        let place = |run: &Run| {
            let bare = run
                .labels
                .as_ref()
                .is_some_and(|l| l.len() == 1 && l[0].is_empty());
            bare.then(|| self.slots[run.slots[0]].rect)
        };
        // The one piece of text between two heights in the column of a button.
        let only_text = |area: &Rect, from: f64, to: f64| {
            let mut found = self
                .segs
                .iter()
                .filter(|s| s.y < from && s.y > to && s.x0 > area.x0 - 8.0 && s.x0 < area.x1 + 8.0);
            let first = found.next().filter(|s| s.anchor.is_none())?;
            found.next().is_none().then(|| first.text.trim().to_owned())
        };
        let mut start = 0;
        while start < runs.len() {
            let mut labels: Vec<String> = Vec::new();
            let first = place(&runs[start]);
            let owner = first.and_then(|area| {
                let above = self.row_above(area.y1, (area.x0 - 30.0, area.x1));
                above.first()?.anchor
            });
            let mut here = first.filter(|_| owner.is_some());
            while let Some(area) = here {
                let next = runs.get(start + labels.len() + 1).and_then(place);
                let next = next.filter(|n| {
                    (n.x0 - area.x0).abs() < 3.0 && area.y0 - n.y1 < area.height() * 3.0
                });
                let floor = next.map_or(area.y0 - area.height() * 2.0, |n| n.y0);
                let Some(text) = only_text(&area, area.y0 + 1.0, floor) else {
                    labels.clear();
                    break;
                };
                labels.push(text);
                here = next;
            }
            let count = labels.len();
            if count > 1 {
                for (run, label) in runs[start..].iter_mut().zip(labels) {
                    run.labels = Some(vec![label]);
                    run.owner = owner;
                }
            }
            start += count.max(1);
        }
    }

    fn note_texts(&mut self) {
        let labels_a_place = |s: &Seg| {
            self.slots.iter().any(|slot| {
                let gap = slot.rect.x0 - s.x1;
                s.on_row(&slot.rect) && gap > -3.0 && gap < NEAR * 1.5
            })
        };
        let at_button = |s: &Seg| self.slots.iter().any(|b| b.button && s.on_row(&b.rect));
        let headings = (0..self.segs.len()).filter(|i| {
            let s = &self.segs[*i];
            s.owner.is_none() && s.anchor.is_none() && !labels_a_place(s)
        });
        let headings = headings.collect();
        self.at_button = self.segs.iter().map(at_button).collect();
        self.headings = headings;
    }

    /// Text above `area` that is neither a question nor the label of another place.
    fn headings<'a>(&'a self, area: &'a Rect) -> impl Iterator<Item = &'a Seg> {
        let all = self.headings.iter().map(|i| &self.segs[*i]);
        all.filter(|s| s.y > area.y1)
    }

    /// Whether a heading over the column of `area`, right of where the questions start, says
    /// that the column is for points or for the teacher.
    fn foreign_heading(&self, area: &Rect, question: f64) -> bool {
        let gap = |r: &Rect, s: &Seg| (r.x0 - s.x1).max(s.x0 - r.x1).max(0.0);
        self.headings(area).any(|s| {
            if s.x0 <= question + 20.0 {
                return false;
            }
            let own = gap(area, s);
            // "For teacher use only" can cover more than the column right below it.
            (is_other_person(&s.text) && own < 120.0)
                || ((is_foreign(&s.text) || is_score_note(&s.text))
                    && own < 20.0
                    && !self
                        .slots
                        .iter()
                        .any(|o| rows_match(&o.rect, area) && gap(&o.rect, s) < own))
        })
    }

    /// Whether a narrow heading such as "Hours" stands over the column of `area`. With
    /// `in_table`, only a heading that has another one left of it counts, and not a page title.
    fn column_heading(&self, area: &Rect, in_table: bool) -> bool {
        let nearest = self
            .headings(area)
            .filter(|s| s.x0 >= area.x0 - 20.0 && s.x1 <= area.x1 + 40.0)
            .filter(|s| !(s.text.trim_end().ends_with(':') && header_label(&s.text).is_some()))
            .min_by(|a, b| a.y.total_cmp(&b.y));
        nearest.is_some_and(|s| {
            let row = || {
                self.headings(area)
                    .any(|o| (o.y - s.y).abs() < 3.0 && o.x1 < s.x0)
            };
            !is_answer_word(&s.text) && (!in_table || row())
        })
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

/// Whether `text` starts with one word in brackets and goes on after it.
fn has_word_cue(text: &str) -> bool {
    let inside = text.strip_prefix('(').and_then(|t| t.split_once(')'));
    inside.is_some_and(|(word, rest)| {
        !word.is_empty()
            && word.chars().all(char::is_alphabetic)
            && !is_foreign(word)
            && rest.chars().any(char::is_alphabetic)
    })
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

/// How many cells from `from` on form a printed blank such as `____` or `........`.
pub(super) fn blank_run(line: &Line, from: usize) -> usize {
    let kind = |text: &str| match text.chars().next() {
        Some('_') if text.chars().all(|c| c == '_') => Some('_'),
        Some('.' | '\u{2026}') if text.chars().all(|c| matches!(c, '.' | '\u{2026}')) => Some('.'),
        _ => None,
    };
    let cells = &line.cells[from..];
    let Some(mark) = cells.first().and_then(|c| kind(&c.text)) else {
        return 0;
    };
    let run = cells
        .iter()
        .take_while(|c| kind(&c.text) == Some(mark))
        .count();
    let width = cells[run - 1].x1 - cells[0].x0;
    let long = if mark == '_' {
        run >= 3 || width >= 20.0
    } else {
        // Three dots are just an ellipsis.
        width >= 24.0
    };
    if long { run } else { 0 }
}

fn cut_line(line: &Line, index: usize, row: &[&Rect], segs: &mut Vec<Seg>) {
    let mut open: Option<Seg> = None;
    let mut at = 0;
    while at < line.cells.len() {
        let run = blank_run(line, at);
        if run > 0 {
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

/// Whether `prompt` holds a whole other question with its number, after its own.
fn is_inside(anchor: &Anchor, prompt: &str) -> bool {
    let text = anchor.text.as_str();
    let prompt = compact(prompt);
    let forms = [
        format!("{}.{text}", anchor.number),
        format!("{}){text}", anchor.number),
    ];
    anchor.part.is_none()
        && text.chars().filter(|c| c.is_alphanumeric()).count() >= 2
        && forms.iter().any(|f| {
            prompt
                .match_indices(f.as_str())
                .any(|(at, _)| at > 1 && !prompt[..at].ends_with(|c: char| c.is_ascii_digit()))
        })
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
    // The same questions in the same order, which also settles repeated ones.
    // In a list of bare numbers from top to bottom, the place in the list is the number.
    let bare = wanted.len() == anchors.len()
        && wanted
            .iter()
            .all(|(number, text)| number.is_none() && text.is_empty())
        && anchors.iter().enumerate().all(|(i, a)| {
            let first = &anchors[0];
            a.text.is_empty()
                && a.part.is_none()
                && usize::try_from(a.number) == Ok(i + 1)
                && (a.page != first.page || (a.x0 - first.x0).abs() < COLUMN)
        });
    let in_order = wanted.len() == anchors.len()
        && wanted.iter().zip(anchors).all(|((number, text), a)| {
            number.is_none_or(|n| n == a.number) && same_question(&a.text, text)
        });
    if in_order || bare {
        return (0..anchors.len()).map(Some).collect();
    }
    let mut found: Vec<Option<usize>> = (0..prompts.len())
        .map(|index| {
            let (number, text) = &wanted[index];
            if text.is_empty() {
                let mut same =
                    (0..anchors.len()).filter(|i| number.is_some_and(|n| n == anchors[*i].number));
                let only = same.next().filter(|i| anchors[*i].text.is_empty())?;
                return same.next().is_none().then_some(only);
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
