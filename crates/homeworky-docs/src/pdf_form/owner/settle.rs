//! The whole-page check for sheets without form fields.
//!
//! Printed blanks have no names, so a single odd one means that the page may be read wrongly.
//! Answers are placed on such a page only when every question and every place on it pair up and
//! nothing is left over. Otherwise all of its answers go on the answer page.

use super::super::layout::{PageLayout, Rect};
use super::super::matching::{asks_for_a_letter, is_answer_word, is_header_word, strip_letter};
use super::{COLUMN, Map, NEAR, Numbers, PageMap, Seg, Spot, body, last_sentence};

impl Map {
    /// Takes back every place on pages where questions and places do not pair up.
    ///
    /// `choices` says for each printed question whether it has lettered choices, and `figures`
    /// whether it is about a drawing.
    pub(in super::super) fn settle(
        &mut self,
        layouts: &[Option<PageLayout>],
        choices: &[bool],
        figures: &[bool],
    ) {
        for page in 0..self.pages.len() {
            let Some(layout) = layouts.get(page).and_then(Option::as_ref) else {
                continue;
            };
            let Some(map) = self.pages[page].as_ref() else {
                continue;
            };
            let leading = self.unlabeled_start(map, page);
            let odd = leading || self.is_odd(map, page);
            let uneven = map.numbers == Numbers::BeforeBlank
                && (self.has_uneven_boxes(map, page, choices)
                    // Where one box is a figure, the others may be too.
                    || map.drawn_below().iter().any(|(_, a)| figures[*a]));
            // A question with one doubtful place loses all of its places.
            let doubtful: Vec<usize> = if uneven {
                map.drawn_below().into_iter().map(|(_, a)| a).collect()
            } else {
                map.lone_shapes(layout)
            };
            let space = self.has_even_space(map, page, layout, choices);
            if leading && let Some(last) = self.anchors.iter().rposition(|a| a.page < page) {
                // Its box may be the one at the top of this page.
                let before = self.anchors[last].page;
                self.take_back(before, |anchor| anchor == last);
                self.cut_off.insert(last);
            }
            self.take_back(page, |anchor| odd || doubtful.contains(&anchor));
            if let Some(map) = self.pages[page].as_mut() {
                map.space = space;
            }
        }
    }

    /// Whether answers may go into the empty space below the questions of a page.
    pub(in super::super) fn leaves_space(&self, anchor: usize) -> bool {
        let page = self.anchors[anchor].page;
        let map = self.pages.get(page).and_then(Option::as_ref);
        !self.cut_off.contains(&anchor) && map.is_some_and(|m| m.space)
    }

    pub(super) fn take_back(&mut self, page: usize, from: impl Fn(usize) -> bool) {
        if let Some(map) = self.pages[page].as_mut() {
            for (spot, _) in &mut map.found {
                if matches!(spot, Spot::Question { anchor, .. } if from(*anchor)) {
                    *spot = Spot::Unclear;
                }
            }
        }
    }

    fn on_page(&self, page: usize) -> impl Iterator<Item = (usize, &super::Anchor)> {
        self.anchors
            .iter()
            .enumerate()
            .filter(move |(_, a)| a.page == page)
    }

    /// Whether a place stands above the first question without a label of its own. It could
    /// belong to the question below it, and then every box does.
    pub(super) fn unlabeled_start(&self, map: &PageMap, page: usize) -> bool {
        let Some(first) = self.on_page(page).map(|(_, a)| a.y).reduce(f64::max) else {
            return map
                .slots
                .iter()
                .enumerate()
                .any(|(i, s)| !s.button && !map.has_label(i));
        };
        (0..map.slots.len()).any(|i| {
            !map.slots[i].button && map.slots[i].rect.y0 > first + 4.0 && !map.has_label(i)
        })
    }

    /// Whether some place or question on the page is left over or hard to explain.
    fn is_odd(&self, map: &PageMap, page: usize) -> bool {
        let first = self
            .on_page(page)
            .map(|(_, a)| a.y)
            .fold(f64::MIN, f64::max);
        // "1. ____ What is 3 + 4?" with room below it, or with a heading, may be for points.
        let margin = (0..map.slots.len()).any(|i| map.starts_a_question(i))
            && self.has_margin_column(map, page);
        if margin {
            return true;
        }
        for (index, slot) in map.slots.iter().enumerate() {
            let (spot, header) = &map.found[index];
            if header.is_some() || slot.rect.y0 > first + 4.0 {
                continue;
            }
            match spot {
                Spot::Other => {}
                Spot::Unclear => return true,
                Spot::Question { anchor, .. } => {
                    if map.numbers == Numbers::BeforeBlank && map.is_explained_away(index, *anchor)
                    {
                        return true;
                    }
                }
            }
        }
        map.numbers == Numbers::AfterBlank && self.has_margin_column(map, page)
    }

    /// Whether the blanks in front of the numbers could be for points and not for answers: they
    /// have a heading, or the sheet leaves space to write below each question.
    pub(super) fn has_margin_column(&self, map: &PageMap, page: usize) -> bool {
        let headed = map.slots.iter().any(|slot| {
            let above = map
                .headings(&slot.rect)
                .filter(|s| s.x0 < slot.rect.x1 && s.x1 > slot.rect.x0)
                .min_by(|a, b| a.y.total_cmp(&b.y));
            above.is_some_and(|s| {
                s.x1 < slot.rect.x1 + 30.0
                    && s.y - slot.rect.y1 < 90.0
                    && !is_answer_word(&s.text)
                    && !asks_for_a_letter(&s.text)
            })
        });
        let roomy = self.on_page(page).any(|(index, a)| {
            self.next_below(index)
                .is_some_and(|y| a.end.0 - y > a.end.1 * 4.0)
        });
        headed || roomy
    }

    /// Whether drawn lines and boxes do not come as one equal place for each question.
    fn has_uneven_boxes(&self, map: &PageMap, page: usize, choices: &[bool]) -> bool {
        let drawn = map.drawn_below();
        let same_column =
            |a: usize, b: usize| (self.anchors[a].x0 - self.anchors[b].x0).abs() < COLUMN;
        let uneven = drawn.iter().enumerate().any(|(at, (slot, anchor))| {
            drawn[..at].iter().any(|(other, neighbor)| {
                let (a, b) = (&map.slots[*slot], &map.slots[*other]);
                same_column(*anchor, *neighbor)
                    && a.outline == b.outline
                    && (a.rect.width() - b.rect.width()).abs() > 4.0
            })
        });
        let owned = |index: usize| {
            map.found
                .iter()
                .any(|(s, _)| matches!(s, Spot::Question { anchor, .. } if *anchor == index))
        };
        uneven
            || self.on_page(page).any(|(index, _)| {
                !owned(index)
                    && !choices.get(index).copied().unwrap_or(false)
                    && drawn.iter().any(|(_, other)| same_column(index, *other))
            })
    }

    /// Whether the page has nothing but questions with room below each, or lettered choices.
    fn has_even_space(
        &self,
        map: &PageMap,
        page: usize,
        layout: &PageLayout,
        choices: &[bool],
    ) -> bool {
        let Some(first) = self.on_page(page).map(|(_, a)| a.y).reduce(f64::max) else {
            return false;
        };
        let below = |r: &Rect| r.y0 < first + 8.0;
        let free = map.slots.iter().all(|s| !below(&s.rect))
            && !layout.boxes.iter().any(below)
            && !layout.rules.iter().any(below)
            && !layout.obstacles.iter().any(below);
        // Print on the row of a question that is not part of it, such as "True   False".
        let extra = map.segs.iter().any(|s| {
            s.owner.is_none()
                && self
                    .on_page(page)
                    .any(|(_, a)| (a.y - s.y).abs() < 3.0 && s.x0 > a.x0)
        });
        // The same in one piece with the question: "Ice is hot. True False".
        let loose = self.on_page(page).any(|(index, _)| {
            let own = map.segs.iter().filter(|s| s.owner == Some(index));
            let text: Vec<&str> = own.map(|s| body(s).trim()).collect();
            let text = text.join(" ");
            let (tail, finished) = last_sentence(&text);
            let choices = choices.get(index).copied().unwrap_or(false);
            finished && !choices && !tail.is_empty() && !tail.starts_with(['(', '['])
        });
        // Headings side by side, as in "Question   Answer", make the space on the right the place.
        let heads = |t: &Seg| t.y > first + 4.0 && t.anchor.is_none() && !is_header_word(&t.text);
        let table = map.segs.iter().filter(|s| heads(s)).any(|s| {
            map.segs
                .iter()
                .any(|t| heads(t) && (t.y - s.y).abs() < 3.0 && t.x0 > s.x1 + NEAR)
        });
        !table
            && !loose
            && free
            && !extra
            && self.on_page(page).all(|(index, a)| {
                choices.get(index).copied().unwrap_or(false)
                    || self
                        .next_below(index)
                        .is_none_or(|y| a.end.0 - y > a.end.1 * 2.8)
            })
    }
}

impl PageMap {
    /// Questions with a single short line or a single small box below, which is as likely a
    /// figure as a place.
    fn lone_shapes(&self, layout: &PageLayout) -> Vec<usize> {
        let drawn = self.drawn_below();
        let wide = (layout.visible.width() - 2.0 * 72.0) * 0.6;
        drawn
            .iter()
            .filter(|(index, _)| {
                let slot = &self.slots[*index];
                let lines = !slot.outline && slot.rows.len() > 1;
                let twin = drawn.iter().any(|(other, _)| {
                    let b = &self.slots[*other];
                    other != index
                        && b.outline == slot.outline
                        && (b.rect.width() - slot.rect.width()).abs() <= 4.0
                });
                !lines && !twin && slot.rect.width() < wide
            })
            .map(|(_, anchor)| *anchor)
            .collect()
    }

    /// The drawn places below a question, by question.
    fn drawn_below(&self) -> Vec<(usize, usize)> {
        self.found
            .iter()
            .enumerate()
            .filter_map(|(index, (spot, _))| match spot {
                Spot::Question { anchor, .. }
                    if self.slots[index].drawn
                        && self.answer_lines[index].is_none()
                        && self.is_below(index, *anchor) =>
                {
                    Some((index, *anchor))
                }
                _ => None,
            })
            .collect()
    }

    /// Whether a blank stands between the number of a question and its first word.
    fn starts_a_question(&self, index: usize) -> bool {
        let bare = |s: &Seg| s.anchor.is_some() && body(s).trim().is_empty();
        self.left(index)
            .is_some_and(|(s, gap)| gap < NEAR && bare(s))
            && self
                .right(index)
                .is_some_and(|(s, gap)| gap < NEAR && s.text.starts_with(char::is_uppercase))
    }

    /// Whether a place has a short label on its row, as in `Title: ____`.
    fn has_label(&self, index: usize) -> bool {
        self.found[index].1.is_some()
            || self.left(index).is_some_and(|(s, gap)| {
                gap < NEAR
                    && s.anchor.is_none()
                    && !is_answer_word(&s.text)
                    && (s.text.trim_end().ends_with(':') || s.text.split_whitespace().count() <= 4)
            })
    }

    /// Whether a place is below the last line of its question, and not on a row of its text.
    fn is_below(&self, index: usize, anchor: usize) -> bool {
        let area = &self.slots[index].rect;
        !self
            .segs
            .iter()
            .any(|s| s.owner == Some(anchor) && s.on_row(area))
    }

    /// Whether the print around a blank says that it is about something else than the question:
    /// a unit after a finished question, or a second sentence before the blank.
    fn is_explained_away(&self, index: usize, anchor: usize) -> bool {
        let area = &self.slots[index].rect;
        let Some((seg, _)) = self.left(index).filter(|(s, _)| s.owner == Some(anchor)) else {
            return false;
        };
        let finished = body(seg).trim_end().ends_with(['.', '?', '!']);
        let after = self.right(index).filter(|(s, gap)| {
            let for_next = self
                .next(index)
                .is_some_and(|n| n.rect.x0 >= s.x1 - 3.0 && n.rect.x0 - s.x1 < NEAR);
            *gap < NEAR && !for_next && s.text.chars().any(char::is_alphanumeric)
        });
        if finished && after.is_some() {
            return true;
        }
        let own: Vec<&Seg> = self
            .segs
            .iter()
            .filter(|s| {
                let before = s.y > seg.y + 3.0 || ((s.y - seg.y).abs() <= 3.0 && s.x0 < area.x0);
                s.owner == Some(anchor) && before
            })
            .collect();
        // A part such as "b) Halve it." starts over.
        let start = own
            .iter()
            .rposition(|s| strip_letter(body(s)).0.is_some())
            .unwrap_or(0);
        let text: Vec<&str> = own[start..].iter().map(|s| body(s).trim()).collect();
        has_second_sentence(&text.join(" "))
    }
}

/// Whether `text` goes on for three or more words after a finished sentence and then stops, as
/// in "Is ice a solid? How sure are you".
fn has_second_sentence(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    let ends = |word: &str| {
        let title = word.ends_with('.')
            && word.chars().count() <= 4
            && word.starts_with(char::is_uppercase);
        word.ends_with(['.', '?', '!']) && !title
    };
    let open = |from: usize| {
        let tail = &words[from..];
        tail.iter()
            .filter(|w| w.chars().any(char::is_alphabetic))
            .count()
            >= 3
    };
    // A second sentence that is finished too is part of a longer question.
    let last = words.iter().rposition(|w| ends(w));
    last.is_some_and(|at| open(at + 1))
}

#[cfg(test)]
mod tests {
    use super::has_second_sentence;

    #[test]
    fn a_second_sentence_before_a_blank_is_noticed() {
        assert!(has_second_sentence("Is ice a solid? How sure are you"));
        assert!(has_second_sentence("Explain it. Your score for this is"));
        assert!(!has_second_sentence("The capital of Peru is"));
        assert!(!has_second_sentence("Mr. Fox lives in the"));
        assert!(!has_second_sentence("Solve 2x = 4. x ="));
        assert!(!has_second_sentence("Read it. Who wrote it?"));
    }
}
