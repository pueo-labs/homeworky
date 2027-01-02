//! Finds formulas in Markdown without touching money, code or ordinary prose.

use std::borrow::Cow;

use super::text::flat_script;
use super::{MAX_FORMULA_BYTES, MathNode, parse_with_tex};

/// Markdown longer than this is not searched for formulas.
const MAX_DOCUMENT_BYTES: usize = 4 * 1024 * 1024;
/// Formulas in one document. Later ones are left as they are.
const MAX_SPANS: usize = 5_000;
/// Unicode noncharacters, reserved for internal use, that mark a formula's place.
const MARK_OPEN: char = '\u{fdd0}';
const MARK_CLOSE: char = '\u{fdd1}';

/// One formula found in Markdown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MathSpan {
    /// Source with its delimiters, unchanged.
    pub raw: String,
    /// Whether it was written as a formula on its own line.
    pub display: bool,
    /// Parsed formula, or `None` when it uses something outside the supported subset.
    pub math: Option<MathNode>,
    /// Source between the delimiters, written so that other tools read it the same way.
    tex: String,
    /// Script that belongs to the word before it, as in `H$_2$O`.
    attached: bool,
}

impl MathSpan {
    /// Readable text with one entry for each step, or the unchanged source when unsupported.
    #[must_use]
    pub fn unicode_lines(&self) -> Vec<String> {
        match &self.math {
            Some(node) if self.display => node.to_unicode_lines(),
            Some(node) => vec![node.to_unicode()],
            None => self.raw.lines().map(str::to_owned).collect(),
        }
    }

    /// Source with plain dollar delimiters and braces around every exponent, as other Markdown
    /// tools expect. They read `x^10` as x to the first power, then 0.
    #[must_use]
    pub fn to_dollar_tex(&self) -> String {
        if self.math.is_none() {
            return self.raw.clone();
        }
        if let Some(runs) = self.script_runs() {
            // Pandoc writes subscripts as `~2~` and superscripts as `^2^`.
            return runs
                .iter()
                .map(|(place, text)| match place {
                    ScriptPlace::Line => text.clone(),
                    ScriptPlace::Below => format!("~{text}~"),
                    ScriptPlace::Above => format!("^{text}^"),
                })
                .collect();
        }
        let mark = if self.display { "$$" } else { "$" };
        format!("{mark}{}{mark}", self.tex)
    }

    /// Text pieces when this is only a script on the word before it, as in `H$_2$O`. An equation
    /// of its own would have an empty base there.
    #[must_use]
    pub fn script_runs(&self) -> Option<Vec<(ScriptPlace, String)>> {
        self.math
            .as_ref()
            .filter(|_| self.attached)
            .and_then(script_parts)
    }

    /// Words for read-aloud, or the unchanged source when unsupported.
    #[must_use]
    pub fn to_speech(&self) -> String {
        self.math
            .as_ref()
            .map_or_else(|| self.raw.clone(), MathNode::to_speech)
    }
}

/// Where a piece of [`MathSpan::script_runs`] stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptPlace {
    /// On the line, such as a degree sign.
    Line,
    /// Subscript.
    Below,
    /// Superscript.
    Above,
}

/// Scripts of a formula that has no base and no inner structure, or a single symbol.
fn script_parts(math: &MathNode) -> Option<Vec<(ScriptPlace, String)>> {
    let (base, sub, sup) = match math {
        MathNode::Script { base, sub, sup } => (base, sub, sup),
        // `\_` and `\$` are left alone, because they mean something in Markdown.
        MathNode::Symbol { text, .. } if !text.is_ascii() || *text == "%" => {
            return Some(vec![(ScriptPlace::Line, (*text).to_owned())]);
        }
        _ => return None,
    };
    if !base.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    if let Some(sub) = sub {
        out.push((ScriptPlace::Below, flat_script(sub)?));
    }
    if let Some(sup) = sup {
        out.push(match flat_script(sup)? {
            degree if degree == "∘" => (ScriptPlace::Line, "°".to_owned()),
            text => (ScriptPlace::Above, text),
        });
    }
    Some(out)
}

/// Part of a line from [`MathDocument::pieces`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    /// Ordinary Markdown.
    Text(&'a str),
    /// Formula.
    Math(&'a MathSpan),
}

/// Markdown with every formula replaced by a short marker.
///
/// A caller can split [`MathDocument::text`] into lines, table cells and styled runs as usual,
/// because a marker holds no Markdown characters, and then turn markers back into formulas
/// with [`MathDocument::pieces`] or [`MathDocument::render`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MathDocument {
    /// Markdown with markers.
    pub text: String,
    /// Formulas in reading order.
    pub spans: Vec<MathSpan>,
}

impl MathDocument {
    /// Finds and parses the formulas in `markdown`.
    #[must_use]
    pub fn parse(markdown: &str) -> Self {
        let searchable = markdown.len() <= MAX_DOCUMENT_BYTES
            && markdown.contains(['$', '\\'])
            && !markdown.contains([MARK_OPEN, MARK_CLOSE]);
        if !searchable {
            return Self {
                text: markdown.to_owned(),
                spans: Vec::new(),
            };
        }
        let mut scanner = Scanner {
            md: markdown,
            pos: 0,
            line_end: 0,
            text_before: false,
            in_table: false,
            out: Self {
                text: String::with_capacity(markdown.len()),
                spans: Vec::new(),
            },
        };
        scanner.run();
        scanner.out
    }

    /// Splits part of [`MathDocument::text`] into ordinary text and formulas.
    #[must_use]
    pub fn pieces<'a>(&'a self, part: &'a str) -> Vec<Piece<'a>> {
        let mut out = Vec::new();
        let mut rest = part;
        while let Some(start) = rest.find(MARK_OPEN) {
            let after = &rest[start + MARK_OPEN.len_utf8()..];
            let found = after.find(MARK_CLOSE).and_then(|end| {
                let span = self.spans.get(after[..end].parse::<usize>().ok()?)?;
                Some((span, &after[end + MARK_CLOSE.len_utf8()..]))
            });
            let Some((span, tail)) = found else { break };
            if start > 0 {
                out.push(Piece::Text(&rest[..start]));
            }
            out.push(Piece::Math(span));
            rest = tail;
        }
        if !rest.is_empty() {
            out.push(Piece::Text(rest));
        }
        out
    }

    /// Puts `render`'s text in place of every formula in `part`.
    #[must_use]
    pub fn render(&self, part: &str, render: impl Fn(&MathSpan) -> String) -> String {
        if self.spans.is_empty() {
            return part.to_owned();
        }
        self.pieces(part)
            .into_iter()
            .map(|piece| match piece {
                Piece::Text(t) => Cow::Borrowed(t),
                Piece::Math(span) => Cow::Owned(render(span)),
            })
            .collect()
    }

    /// The formula when `line` holds one display formula and nothing else.
    #[must_use]
    pub fn display_line(&self, line: &str) -> Option<&MathSpan> {
        let number = line
            .trim()
            .strip_prefix(MARK_OPEN)?
            .strip_suffix(MARK_CLOSE)?;
        let span = self.spans.get(number.parse::<usize>().ok()?)?;
        span.display.then_some(span)
    }
}

/// Markdown with every supported formula as readable Unicode text.
#[must_use]
pub fn markdown_math_to_unicode(markdown: &str) -> String {
    let doc = MathDocument::parse(markdown);
    doc.render(&doc.text, |span| span.unicode_lines().join("\n"))
}

/// Markdown with every supported formula as words.
#[must_use]
pub fn markdown_math_to_speech(markdown: &str) -> String {
    let doc = MathDocument::parse(markdown);
    let mut out = String::with_capacity(doc.text.len());
    let mut after_script = false;
    for piece in doc.pieces(&doc.text) {
        match piece {
            Piece::Text(text) => {
                // `H$_2$O` is said as separate words.
                if after_script && text.starts_with(char::is_alphanumeric) {
                    out.push(' ');
                }
                out.push_str(text);
                after_script = false;
            }
            Piece::Math(span) => {
                if span.attached {
                    out.push(' ');
                }
                // Unsupported source stays as written, on one line so it is read as one piece.
                out.push_str(&span.to_speech().lines().collect::<Vec<_>>().join(" "));
                after_script = span.attached;
            }
        }
    }
    out
}

struct Scanner<'a> {
    md: &'a str,
    pos: usize,
    /// End of the line that holds `pos`, kept so a long line is only measured once.
    line_end: usize,
    /// Whether the current line already has words, so a `$$` is not on its own line.
    text_before: bool,
    /// Whether the current line is a table row, where `\|` is an escaped `|`.
    in_table: bool,
    out: MathDocument,
}

impl<'a> Scanner<'a> {
    fn rest(&self) -> &'a str {
        &self.md[self.pos..]
    }

    /// The rest of the current line, including its line break.
    fn rest_of_line(&mut self) -> &'a str {
        if self.pos >= self.line_end {
            self.line_end = self.pos + first_line(self.rest()).len();
        }
        &self.md[self.pos..self.line_end]
    }

    fn copy(&mut self, bytes: usize) {
        let end = self.pos + bytes;
        let part = &self.md[self.pos..end];
        self.out.text.push_str(part);
        self.pos = end;
        let tail = part.rfind('\n').map_or(part, |i| {
            self.text_before = false;
            &part[i + 1..]
        });
        self.text_before |= tail
            .contains(|c: char| !(c.is_whitespace() || c.is_ascii_digit() || ">*-+|.".contains(c)));
    }

    /// Notes whether the line that starts here belongs to a table.
    fn enter_line(&mut self) {
        let mut lines = self.rest().split('\n');
        let line = lines.next().unwrap_or_default();
        let row = line.trim_start_matches(['>', ' ', '\t']).trim_end();
        let is_rule = |l: &str| {
            l.contains('-')
                && l.contains('|')
                && l.chars()
                    .all(|c| matches!(c, '|' | '-' | ':' | '>' | ' ' | '\t' | '\r'))
        };
        self.in_table = row.contains('|')
            && (self.in_table
                || (row.len() > 1 && row.starts_with('|') && row.ends_with('|'))
                || lines.next().is_some_and(is_rule));
    }

    /// Parses `body` and returns the formula with TeX for other tools.
    fn parse_body(&self, body: &str) -> (Option<MathNode>, String) {
        let body = if self.in_table && body.contains("\\|") {
            Cow::Owned(body.replace("\\|", "|"))
        } else {
            Cow::Borrowed(body)
        };
        let Ok((math, tex)) = parse_with_tex(&body) else {
            return (None, String::new());
        };
        let tex = tex.split_whitespace().collect::<Vec<_>>().join(" ");
        let tex = if self.in_table {
            // A bare `|` would end the table cell.
            tex.replace('|', "\\vert ").trim_end().to_owned()
        } else {
            tex
        };
        (Some(math), tex)
    }

    /// Records a formula and moves past it.
    fn push_span(&mut self, bytes: usize, display: bool, (math, tex): (Option<MathNode>, String)) {
        self.text_before = true;
        let raw = self.md[self.pos..self.pos + bytes].to_owned();
        self.out.text.push(MARK_OPEN);
        self.out.text.push_str(&self.out.spans.len().to_string());
        self.out.text.push(MARK_CLOSE);
        self.out.spans.push(MathSpan {
            raw,
            display,
            math,
            tex,
            attached: false,
        });
        self.pos += bytes;
    }

    fn run(&mut self) {
        let mut line_start = true;
        // An unclosed `\begin` makes the same search fail again, so stop after a few.
        let mut failed_environments = 0usize;
        while self.pos < self.md.len() {
            if self.out.spans.len() >= MAX_SPANS {
                self.copy(self.md.len() - self.pos);
                return;
            }
            if line_start {
                self.enter_line();
                if self.copy_code_fence() {
                    continue;
                }
                let indent = self.rest().len() - self.rest().trim_start_matches([' ', '\t']).len();
                if failed_environments < 16 && self.rest()[indent..].starts_with("\\begin{") {
                    self.copy(indent);
                    if !self.try_environment() {
                        failed_environments += 1;
                        self.copy(1);
                    }
                    line_start = false;
                    continue;
                }
            }
            let rest = self.rest();
            let Some(c) = rest.chars().next() else { return };
            line_start = c == '\n';
            match c {
                '`' => self.copy_inline_code(),
                '$' => self.try_dollars(),
                '\\' => {
                    let taken = match rest.as_bytes().get(1) {
                        Some(b'(') => self.try_bracketed("\\(", "\\)", false),
                        Some(b'[') => self.try_bracketed("\\[", "\\]", true),
                        _ => false,
                    };
                    if !taken {
                        let escaped = rest.as_bytes().get(1).is_some_and(u8::is_ascii_punctuation);
                        self.copy(if escaped { 2 } else { 1 });
                    }
                }
                _ => {
                    let plain = rest
                        .find(['`', '$', '\\', '\n'])
                        .map_or(rest.len(), |i| i.max(c.len_utf8()));
                    self.copy(plain);
                }
            }
        }
    }

    fn copy_code_fence(&mut self) -> bool {
        let Some((mark, length)) = fence_mark(first_line(self.rest())) else {
            return false;
        };
        self.copy(first_line(self.rest()).len());
        while self.pos < self.md.len() {
            let line = first_line(self.rest());
            self.copy(line.len());
            if fence_mark(line).is_some_and(|(m, n)| m == mark && n >= length)
                && line
                    .trim()
                    .trim_start_matches(['>', ' '])
                    .chars()
                    .all(|c| c == mark)
            {
                break;
            }
        }
        true
    }

    fn copy_inline_code(&mut self) {
        let line = self.rest_of_line();
        let ticks = line.bytes().take_while(|b| *b == b'`').count();
        let mut at = ticks;
        let limit = line.len().min(MAX_FORMULA_BYTES);
        while at < limit {
            let Some(next) = line[at..].find('`') else {
                break;
            };
            let start = at + next;
            let run = line[start..].bytes().take_while(|b| *b == b'`').count();
            at = start + run;
            if run == ticks {
                self.copy(at);
                return;
            }
        }
        self.copy(ticks);
    }

    fn try_dollars(&mut self) {
        let rest = self.rest();
        let run = rest.bytes().take_while(|b| *b == b'$').count();
        let found = match run {
            1 => self.try_inline_dollar(),
            2 => self.try_bracketed("$$", "$$", true),
            _ => false,
        };
        if !found {
            self.copy(run);
        }
    }

    fn try_inline_dollar(&mut self) -> bool {
        let previous = self.md[..self.pos].chars().next_back();
        let line = self.rest_of_line();
        let bytes = line.as_bytes();
        let mut at = 1usize;
        while at < bytes.len() && at <= MAX_FORMULA_BYTES {
            match bytes[at] {
                b'\\' => at += 2,
                b'`' => return false,
                b'$' => break,
                _ => at += 1,
            }
        }
        if bytes.get(at) != Some(&b'$') {
            return false;
        }
        let body = &line[1..at];
        let after = &line[at + 1..];
        if previous.is_some_and(|c| c.is_alphanumeric() || c == ')')
            && body.starts_with(['^', '_', '\\'])
        {
            return self.try_attached_script(at + 1, body, after);
        }
        if previous.is_some_and(char::is_alphanumeric) {
            return false;
        }
        // In `5 $ + 10 $ = 15 $` the sign follows its amount.
        let after_amount = self.md[..self.pos]
            .trim_end_matches(' ')
            .ends_with(|c: char| c.is_ascii_digit());
        if (after_amount && body.starts_with(' ')) || !is_inline_math(body, after) {
            return false;
        }
        let math = self.parse_body(body);
        // Without a command it may not be math at all, so leave the Markdown alone.
        if math.0.is_none() && !body.contains('\\') {
            return false;
        }
        self.push_span(at + 1, false, math);
        true
    }

    /// `H$_2$O`, `25$^\circ$C` and `10$^{-3}$`: one script on the word before it. `5$\times$10`
    /// has one symbol there.
    fn try_attached_script(&mut self, bytes: usize, body: &str, after: &str) -> bool {
        let spaced = body.contains(char::is_whitespace) && !body.contains('\\');
        let symbol = body.starts_with('\\');
        if spaced || after.starts_with(|c: char| c == '$' || (!symbol && c.is_ascii_digit())) {
            return false;
        }
        let parsed = self.parse_body(body);
        if parsed.0.as_ref().and_then(script_parts).is_none() {
            return false;
        }
        self.push_span(bytes, false, parsed);
        if let Some(span) = self.out.spans.last_mut() {
            span.attached = true;
        }
        true
    }

    fn try_bracketed(&mut self, open: &str, close: &str, display: bool) -> bool {
        let rest = self.rest();
        let Some(length) = find_close(rest, open, close, display) else {
            return false;
        };
        let body = self.unquoted(&rest[open.len()..length]);
        let strong = has_math_sign(&body) && !is_prose(&body);
        let after = rest[length + close.len()..]
            .trim_start_matches([' ', '\t'])
            .chars()
            .next();
        let own_line =
            !self.text_before && after.is_none_or(|c| matches!(c, '\n' | '\r' | '.' | ',' | '|'));
        let plausible = match open {
            // `\[S1\]` is an escaped citation, not a formula.
            "\\[" => strong,
            // `\(note\)` is an escaped remark. `\(x\)` and `\(HCl\)` are math.
            "\\(" => strong || longest_word(&body) <= 3,
            _ if is_shell_like(&body, own_line) => false,
            _ => strong || (body.chars().any(char::is_alphanumeric) && !is_prose(&body)),
        };
        if !plausible {
            return false;
        }
        let end = length + close.len();
        if open == "$$" && rest[end..].starts_with('$') {
            return false;
        }
        let math = self.parse_body(&body);
        self.push_span(end, display, math);
        true
    }

    fn try_environment(&mut self) -> bool {
        let rest = self.rest();
        let Some(name_end) = rest.find('}') else {
            return false;
        };
        let close = format!("\\end{{{}}}", &rest["\\begin{".len()..name_end]);
        let Some(length) = find_close(rest, "\\begin{", &close, true) else {
            return false;
        };
        let end = length + close.len();
        let math = self.parse_body(&self.unquoted(&rest[..end]));
        if math.0.is_none() {
            return false;
        }
        self.push_span(end, true, math);
        true
    }

    /// Body without the `>` marks of a block quote that it continues through.
    fn unquoted(&self, body: &'a str) -> Cow<'a, str> {
        if !body.contains('\n') {
            return Cow::Borrowed(body);
        }
        let line_start = self.md[..self.pos].rfind('\n').map_or(0, |i| i + 1);
        if !self.md[line_start..self.pos].trim_start().starts_with('>') {
            return Cow::Borrowed(body);
        }
        let mut lines = body.lines();
        let mut out = lines.next().unwrap_or_default().to_owned();
        for line in lines {
            out.push('\n');
            let line = line.trim_start();
            out.push_str(line.strip_prefix('>').unwrap_or(line));
        }
        Cow::Owned(out)
    }
}

/// First line including its line break.
fn first_line(text: &str) -> &str {
    text.find('\n').map_or(text, |i| &text[..=i])
}

fn fence_mark(line: &str) -> Option<(char, usize)> {
    let line = line.trim_start_matches(['>', ' ', '\t']);
    let mark = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let length = line.chars().take_while(|c| *c == mark).count();
    (length >= 3).then_some((mark, length))
}

/// Byte offset of `close` in `text`, which starts with `open`.
///
/// Stops at a blank line, a code fence, a repeated opening mark, or the size limit, so a
/// missing closing mark never swallows the rest of the page.
fn find_close(text: &str, open: &str, close: &str, multiline: bool) -> Option<usize> {
    let mut at = open.len();
    while at < text.len() && at <= MAX_FORMULA_BYTES + open.len() {
        let rest = &text[at..];
        if rest.starts_with(close) {
            return Some(at);
        }
        let c = rest.chars().next()?;
        if c == '\n' {
            let next = first_line(&rest[1..]);
            let blank = next.trim_start_matches(['>', ' ', '\t']).trim().is_empty();
            if !multiline || blank || fence_mark(next).is_some() {
                return None;
            }
        }
        if c == '\\' {
            if matches!(open, "\\(" | "\\[") && rest.starts_with(open) {
                return None;
            }
            // `\end{...}` closers start with a backslash, so only skip real escapes.
            let escaped = rest[1..].chars().next().filter(|n| !n.is_alphabetic());
            at += 1 + escaped.filter(|n| *n != '\n').map_or(0, char::len_utf8);
            continue;
        }
        at += c.len_utf8();
    }
    None
}

fn has_math_sign(body: &str) -> bool {
    body.contains([
        '\\', '^', '_', '=', '+', '<', '>', '≤', '≥', '≈', '×', '÷', '√',
    ])
}

/// Letters in the longest word.
fn longest_word(body: &str) -> usize {
    body.split(|c: char| !c.is_alphabetic())
        .map(|w| w.chars().count())
        .max()
        .unwrap_or(0)
}

/// Whether the text between two `$$` is more likely shell source, where `$$` is the process
/// number, as in `kill $$; echo $$`.
fn is_shell_like(body: &str, own_line: bool) -> bool {
    let trimmed = body.trim();
    if trimmed.starts_with([';', ')', ',', '.']) {
        return true;
    }
    if own_line || body.contains('\\') {
        return false;
    }
    let spaced = body.contains(char::is_whitespace);
    spaced && (longest_word(body) >= 3 || !has_math_sign(body))
}

/// Decides whether the text between two dollar signs is a formula and not money.
fn is_inline_math(body: &str, after: &str) -> bool {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return false;
    }
    let signs = has_math_sign(body);
    let padded = (
        body.starts_with(char::is_whitespace),
        body.ends_with(char::is_whitespace),
    );
    match padded {
        (false, false) => {}
        // `$ x = 5 $` is math. `$5 and $` is the gap between two prices.
        // `$ 5 + $ 6` and `$ 20+ fee, b $` are amounts with words or an open sum.
        (true, true)
            if signs
                && (body.contains('\\')
                    || (longest_word(body) < 3
                        && !trimmed.starts_with(['+', '*', '/', '=', '<', '>', ',', ';'])
                        && !trimmed.ends_with(['+', '-', '*', '/', '=', '<', '>', ',', ';']))) => {}
        _ => return false,
    }
    match after.chars().next() {
        Some(c) if c.is_ascii_digit() => return false,
        Some(c) if c.is_alphabetic() && !body.contains('\\') => {
            // `$n$th` is math. `$A$B` is two shell variables.
            let suffix = after
                .split(|c: char| !c.is_alphabetic())
                .next()
                .unwrap_or_default();
            if trimmed.len() != 1 || !["th", "st", "nd", "rd", "s", "ths"].contains(&suffix) {
                return false;
            }
        }
        _ => {}
    }
    if is_prose(body) {
        return false;
    }
    if trimmed.starts_with(|c: char| c.is_ascii_digit()) && !signs {
        let number = trimmed.trim_end_matches('%');
        let is_number = number
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | ','));
        let has_factor = trimmed
            .as_bytes()
            .windows(2)
            .any(|w| w[0].is_ascii_digit() && (w[1].is_ascii_alphabetic() || w[1] == b'('));
        let has_operator = trimmed.contains([' ', '/', '-', '*', ':']);
        return is_number || has_factor || has_operator;
    }
    true
}

/// Words that show the text is a sentence. Commands and `\text{}` do not count.
fn is_prose(body: &str) -> bool {
    const COMMON: [&str; 34] = [
        "and", "or", "to", "the", "for", "is", "are", "was", "of", "per", "each", "if", "you",
        "we", "but", "with", "from", "dollars", "cents", "at", "than", "then", "that", "this",
        "it", "on", "in", "a", "plus", "minus", "total", "bill", "was", "were",
    ];
    if body.contains('\\') {
        return false;
    }
    let words: Vec<&str> = body.split_whitespace().collect();
    if words.len() < 2 {
        return false;
    }
    let is_word = |w: &str, least: usize| w.len() >= least && w.chars().all(char::is_alphabetic);
    let clean = |w: &&str| {
        w.trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase()
    };
    if words
        .iter()
        .map(&clean)
        .any(|w| w.len() > 1 && COMMON.contains(&w.as_str()))
    {
        return true;
    }
    !body.contains(['=', '^']) && words.iter().map(clean).filter(|w| is_word(w, 4)).count() >= 2
}
