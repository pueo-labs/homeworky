//! Finding figure blocks in a draft without ever losing the text around them.
//!
//! Small models forget the closing fence, write the answer inside the block, wrap the whole draft
//! in a `markdown` fence, or leave the JSON unfinished. A block is therefore its JSON object, not
//! everything up to a fence, and whatever else stands there goes back to the draft as text.

use std::borrow::Cow;

use crate::json;

/// Most objects looked for in one block.
const MAX_OBJECTS: usize = 40;

/// A piece of a draft.
pub(super) enum Piece<'a> {
    /// A line with its line end, or the part of one that is not in a block.
    Text(Cow<'a, str>),
    /// The JSON of a figure block, and the quote mark in front of it (`> `) when it is quoted.
    Block { spec: String, quote: &'a str },
}

/// The pieces of a draft, and how many figure blocks were left alone inside other code.
pub(super) struct Pieces<'a> {
    pub(super) list: Vec<Piece<'a>>,
    pub(super) left_as_text: usize,
}

#[derive(Clone, Copy)]
struct Line<'a> {
    /// The whole line with its line end.
    raw: &'a str,
    /// Quote marks at the start, such as `> `.
    quote: &'a str,
    /// The rest, without the line end.
    text: &'a str,
}

/// An open code fence.
#[derive(Clone, Copy)]
struct Open {
    mark: char,
    size: usize,
    depth: usize,
}

pub(super) fn split(markdown: &str) -> Pieces<'_> {
    let lines: Vec<Line<'_>> = markdown.split_inclusive('\n').map(read_line).collect();
    let mut out = Pieces {
        list: Vec::new(),
        left_as_text: 0,
    };
    let mut code: Option<Open> = None;
    // Closing line of a `markdown` wrapper that is being removed.
    let mut wrapper_end: Option<usize> = None;
    let mut looked_for_wrapper = false;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if wrapper_end == Some(i) {
            wrapper_end = None;
            i += 1;
            continue;
        }
        if let Some(open) = code {
            if depth(line.quote) < open.depth {
                // A quote that ends also ends the code in it.
                code = None;
                continue;
            }
            if closes(line, open) {
                code = None;
            } else if figure_fence(line).is_some() {
                out.left_as_text += 1;
            }
        } else if let Some((open, rest)) = figure_fence(line) {
            i = read_block(&lines, i, open, rest, &mut out.list);
            continue;
        } else if let Some((mark, size, info)) = fence(line.text) {
            let open = Open {
                mark,
                size,
                depth: depth(line.quote),
            };
            if !std::mem::replace(&mut looked_for_wrapper, true)
                && let Some(end) = wrapped(&lines, i, open, info)
            {
                wrapper_end = Some(end);
                i += 1;
                continue;
            }
            code = Some(open);
        }
        out.list.push(Piece::Text(Cow::Borrowed(line.raw)));
        i += 1;
    }
    out
}

fn read_line(raw: &str) -> Line<'_> {
    let text = raw.trim_end_matches(['\n', '\r']);
    let mut at = 0;
    while let Some(k) = text[at..].find('>')
        && k <= 3
        && text[at..at + k].bytes().all(|b| b == b' ')
    {
        at += k + 1;
        at += usize::from(text[at..].starts_with(' '));
    }
    Line {
        raw,
        quote: &text[..at],
        text: &text[at..],
    }
}

fn depth(quote: &str) -> usize {
    quote.matches('>').count()
}

/// Fence character, length and info string when `line` is a code fence.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let text = line.trim();
    let mark = text.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let size = text.chars().take_while(|c| *c == mark).count();
    (size >= 3).then(|| (mark, size, text[size..].trim()))
}

fn closes(line: Line<'_>, open: Open) -> bool {
    depth(line.quote) == open.depth
        && fence(line.text)
            .is_some_and(|(m, n, info)| m == open.mark && n >= open.size && info.is_empty())
}

/// The fence of a figure block, and JSON that follows the word `figure` on the same line.
fn figure_fence(line: Line<'_>) -> Option<(Open, &str)> {
    let (mark, size, info) = fence(line.text)?;
    let word = info
        .split(|c: char| c.is_whitespace() || c == '{')
        .next()
        .unwrap_or("");
    if !word.eq_ignore_ascii_case("figure") {
        return None;
    }
    let rest = info[word.len()..].trim_start();
    let open = Open {
        mark,
        size,
        depth: depth(line.quote),
    };
    Some((open, if rest.starts_with('{') { rest } else { "" }))
}

/// Closing line of a `markdown` fence that holds figure blocks with fences of the same length.
fn wrapped(lines: &[Line<'_>], start: usize, open: Open, info: &str) -> Option<usize> {
    let word = info.split_whitespace().next()?;
    if !["markdown", "md"]
        .iter()
        .any(|w| word.eq_ignore_ascii_case(w))
    {
        return None;
    }
    let (mut figures, mut inner) = (false, false);
    let mut last = None;
    for (i, line) in lines.iter().enumerate().skip(start + 1) {
        let Some((mark, size, info)) = fence(line.text) else {
            continue;
        };
        if mark != open.mark || size != open.size {
            continue;
        }
        if !info.is_empty() {
            inner = true;
            figures |= figure_fence(*line).is_some();
        } else if inner {
            inner = false;
            last = Some(i);
        } else {
            return figures.then_some(i);
        }
    }
    // Without a fence of its own at the end, the wrapper still must not hide its figures.
    (figures && last.is_some()).then_some(usize::MAX)
}

/// Reads the block whose fence is line `start`. Returns the line where normal text goes on.
fn read_block<'a>(
    lines: &[Line<'a>],
    start: usize,
    open: Open,
    same_line: &'a str,
    out: &mut Vec<Piece<'a>>,
) -> usize {
    let quote = lines[start].quote;
    // The block reaches to the next fence, or to the end of the quote it is in.
    let end = (start + 1..lines.len())
        .find(|&i| fence(lines[i].text).is_some() || depth(lines[i].quote) < open.depth)
        .unwrap_or(lines.len());
    let closed = lines.get(end).is_some_and(|l| closes(*l, open));
    let inline = same_line.trim_end_matches(open.mark);
    let done_inline = inline.len() + 2 < same_line.len();

    let mut body: Vec<&str> = Vec::with_capacity(end - start);
    if !same_line.is_empty() {
        body.push(if done_inline { inline } else { same_line });
    }
    let own = body.len();
    if !done_inline {
        body.extend(lines[start + 1..end].iter().map(|l| l.text));
    }
    let parts = read_body(&body);
    // First body line after the last JSON. An unclosed block ends there.
    let after = parts
        .iter()
        .rposition(|p| matches!(p, Part::Json(_)))
        .map_or(0, |k| k + 1);
    let next = |body_line: usize| start + 1 + body_line.saturating_sub(own);

    let text_in = |parts: &[Part<'_>]| {
        parts
            .iter()
            .any(|p| matches!(p, Part::Rest(_, t) if !t.trim().is_empty()))
    };
    let (has_text, tail_has_text) = (text_in(&parts), text_in(&parts[after..]));
    let ours = closed && !(tail_has_text && code_is_balanced(&lines[next(own)..]));
    let mut found = false;
    let mut resume = if ours { end + 1 } else { end };
    for (k, part) in parts.into_iter().enumerate() {
        match part {
            Part::Json(spec) => {
                found = true;
                out.push(Piece::Block { spec, quote });
            }
            Part::Rest(line, text) => {
                if k >= after && !ours && found && line >= own && text.len() == body[line].len() {
                    // The block is over, so the rest of the draft is read as usual.
                    resume = next(line);
                    break;
                }
                if has_text || !ours {
                    out.push(Piece::Text(Cow::Owned(format!(
                        "{quote}{}\n",
                        text.trim_end()
                    ))));
                }
            }
        }
    }
    if !found {
        out.push(Piece::Block {
            spec: String::new(),
            quote,
        });
    }
    if done_inline { start + 1 } else { resume }
}

enum Part<'a> {
    Json(String),
    /// Text that is not JSON, with the number of its line.
    Rest(usize, &'a str),
}

/// Sorts the lines of a block into JSON objects and everything else.
fn read_body<'a>(body: &[&'a str]) -> Vec<Part<'a>> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut from = 0;
    let mut tries = 0;
    while i < body.len() {
        let text = &body[i][from..];
        if !text.trim_start().starts_with('{') {
            // Stray brackets after an object are left over from the JSON, not text.
            let stray = text
                .chars()
                .all(|c| c.is_whitespace() || matches!(c, '}' | ']' | ',' | ';'));
            if !(stray && !text.trim().is_empty() && has_json(&out)) {
                out.push(Part::Rest(i, text));
            }
            (i, from) = (i + 1, 0);
            continue;
        }
        tries += 1;
        let end = (tries <= MAX_OBJECTS)
            .then(|| object_end(body, i, from))
            .flatten();
        // After a first object, `{1, 2, 3}` is the student's text and not another figure.
        let named = |to: usize| body[i..=to].iter().any(|l| l.contains("\"kind\""));
        if has_json(&out) && !named(end.map_or(i, |e| e.0)) {
            out.push(Part::Rest(i, text));
            (i, from) = (i + 1, 0);
            continue;
        }
        if let Some((line, column)) = end {
            let mut spec = String::new();
            for (k, l) in body.iter().enumerate().take(line + 1).skip(i) {
                let a = if k == i { from } else { 0 };
                let b = if k == line { column } else { l.len() };
                spec.push_str(&l[a..b]);
                if k < line {
                    spec.push('\n');
                }
            }
            let whole = json::parse(spec.trim()).is_ok();
            if whole || !body[i + 1..line.max(i + 1)].iter().any(|l| is_prose(l)) {
                out.push(Part::Json(spec));
                (i, from) = if body[line][column..].trim().is_empty() {
                    (line + 1, 0)
                } else {
                    (line, column)
                };
                continue;
            }
        }
        // Unfinished JSON: keep what looks like JSON together and give back the rest.
        let mut spec = body[i][from..].to_owned();
        let mut rest = Vec::new();
        let mut blank = false;
        let mut k = i + 1;
        while k < body.len() {
            let l = body[k];
            if l.trim().is_empty() {
                blank = true;
                rest.push(Part::Rest(k, l));
            } else if is_prose(l) || (blank && !rest.is_empty() && l.trim_start().starts_with('{'))
            {
                break;
            } else {
                spec.push('\n');
                spec.push_str(l);
                rest.clear();
            }
            k += 1;
        }
        // JSON that goes on after the text belongs to the same object.
        let mut late = Vec::new();
        while k < body.len() && !body[k].trim_start().starts_with('{') {
            if body[k].trim().is_empty() || is_prose(body[k]) {
                late.push(Part::Rest(k, body[k]));
            } else {
                spec.push('\n');
                spec.push_str(body[k]);
            }
            k += 1;
        }
        out.push(Part::Json(spec));
        out.append(&mut rest);
        out.append(&mut late);
        (i, from) = (k, 0);
    }
    out
}

fn has_json(parts: &[Part<'_>]) -> bool {
    parts.iter().any(|p| matches!(p, Part::Json(_)))
}

/// Line and column after the brace that closes the object starting at `(line, from)`.
fn object_end(body: &[&str], line: usize, from: usize) -> Option<(usize, usize)> {
    let mut open = 0usize;
    for (k, text) in body.iter().enumerate().skip(line) {
        let start = if k == line { from } else { 0 };
        let (mut quoted, mut escaped) = (false, false);
        for (at, c) in text[start..].char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            match c {
                '\\' if quoted => escaped = true,
                '"' => quoted = !quoted,
                '{' if !quoted => open += 1,
                '}' if !quoted => {
                    open = open.saturating_sub(1);
                    if open == 0 {
                        return Some((k, start + at + 1));
                    }
                }
                _ => {}
            }
        }
        // JSON text cannot run over a line end.
        if quoted {
            return None;
        }
    }
    None
}

/// Whether a line inside broken JSON reads like the student's text. When in doubt it does,
/// because text that is lost is worse than JSON that is shown.
fn is_prose(line: &str) -> bool {
    let text = line.trim();
    let Some(first) = text.chars().next() else {
        return false;
    };
    let after_key = |rest: &str| {
        let rest = rest.trim();
        rest.is_empty() || rest.ends_with(',') || rest.starts_with(['"', '[', '{'])
    };
    match first {
        '{' | '}' | ']' | ':' | ',' => false,
        '/' => !text.starts_with("//"),
        '[' => text[1..]
            .trim_start()
            .starts_with(|c: char| !(c.is_ascii_digit() || "\"[{-]".contains(c))),
        '"' => {
            let Some(end) = text[1..].find('"') else {
                return true;
            };
            let (inside, rest) = (&text[1..=end], text[end + 2..].trim_start());
            if rest.is_empty() {
                inside.ends_with(['.', '!', '?'])
            } else {
                !rest.starts_with([':', ',', ']', '}'])
            }
        }
        _ => {
            if text
                .chars()
                .all(|c| c.is_ascii_digit() || c.is_whitespace() || "+-.,[]{}eE".contains(c))
            {
                return false;
            }
            let key = text
                .find(|c: char| !(c.is_ascii_lowercase() || c == '_'))
                .unwrap_or(text.len());
            let rest = text[key..].trim_start();
            !(key > 0 && rest.strip_prefix(':').is_some_and(after_key)
                || ["true", "false", "null"].contains(&&text[..key])
                    && (rest.is_empty() || rest.starts_with([',', ']', '}'])))
        }
    }
}

/// Whether every code fence in `lines` has a partner.
fn code_is_balanced(lines: &[Line<'_>]) -> bool {
    let mut code: Option<Open> = None;
    for line in lines {
        if let Some(open) = code {
            if closes(*line, open) {
                code = None;
            } else if figure_fence(*line).is_some() {
                // That would hide a figure, so the fences were not paired up right.
                return false;
            }
        } else if let Some((mark, size, _)) = fence(line.text) {
            code = Some(Open {
                mark,
                size,
                depth: depth(line.quote),
            });
        }
    }
    code.is_none()
}
