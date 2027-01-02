//! Bounded, dependency-free parser for the LaTeX math that homework drafts use.
//!
//! Models write formulas as LaTeX (`$\frac{1}{2}$`). This module finds those formulas in
//! Markdown, parses a small documented subset into [`MathNode`] trees, and renders them as
//! readable text ([`MathNode::to_unicode`]) or as words ([`MathNode::to_speech`]). The Word
//! exporter builds native equations from the same tree, and [`recompute`] redoes the
//! calculations. Anything outside the subset is an error, and the caller then shows the
//! original text unchanged, so no content is dropped or guessed.

use std::fmt;

pub mod recompute;
mod speech;
mod text;

mod spans;

pub use spans::{
    MathDocument, MathSpan, Piece, ScriptPlace, markdown_math_to_speech, markdown_math_to_unicode,
};

/// Longest formula source that is parsed, in bytes. Longer input is left as it is.
pub const MAX_FORMULA_BYTES: usize = 8 * 1024;
/// Deepest nesting of groups, brackets and arguments.
pub const MAX_DEPTH: usize = 32;
/// Most rows in one matrix or aligned block.
pub const MAX_GRID_ROWS: usize = 64;
/// Most columns in one matrix or aligned block.
pub const MAX_GRID_COLS: usize = 24;

/// How a symbol behaves next to its neighbors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymbolClass {
    /// Ordinary symbol such as `∞` or `∅`.
    Ordinary,
    /// Binary operator such as `+` or `×`. It is a sign when nothing stands before it.
    Binary,
    /// The division slash.
    Slash,
    /// Relation or arrow such as `=` or `→`.
    Relation,
    /// Comma or semicolon.
    Punctuation,
    /// Opening bracket without a partner in the same group, as in `[0, 1)`.
    Open,
    /// Closing bracket without a partner in the same group.
    Close,
    /// Operator with limits such as `∑` or `∫`.
    Large,
    /// Mark that follows its operand, such as `!`, `%` or `′`.
    Postfix,
}

/// Mark drawn over an expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccentKind {
    /// Line above (`\bar`, `\overline`).
    Bar,
    /// Arrow above (`\vec`).
    Vector,
    /// Hat above.
    Hat,
    /// Tilde above.
    Tilde,
    /// One dot above.
    Dot,
    /// Two dots above.
    DoubleDot,
    /// Line below (`\underline`).
    Underline,
    /// Box around (`\boxed`).
    Boxed,
    /// Struck out (`\cancel`).
    Cancel,
}

/// Kind of two-dimensional layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridKind {
    /// Matrix with its brackets, which may be empty.
    Matrix {
        /// Opening bracket.
        open: &'static str,
        /// Closing bracket.
        close: &'static str,
    },
    /// Piecewise definition with a left brace.
    Cases,
    /// Steps lined up at `&`.
    Aligned,
}

/// One parsed formula or part of a formula.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MathNode {
    /// Items side by side.
    Row(Vec<MathNode>),
    /// Number as written, including thousands commas.
    Number(String),
    /// Variable or Greek letter.
    Ident(String),
    /// Bold letter such as a vector name.
    Bold(String),
    /// Operator, relation, bracket or other sign.
    Symbol {
        /// Unicode text.
        text: &'static str,
        /// Spacing and grouping class.
        class: SymbolClass,
    },
    /// Symbol that was already Unicode in the source and has no special meaning here.
    Other(char),
    /// Named function such as `sin`.
    Func(String),
    /// Upright text.
    Text(String),
    /// Explicit space; `true` for a wide one.
    Space(bool),
    /// Fraction.
    Fraction(Box<MathNode>, Box<MathNode>),
    /// Binomial coefficient.
    Binomial(Box<MathNode>, Box<MathNode>),
    /// Root with an optional index.
    Root {
        /// Index, as in a cube root.
        index: Option<Box<MathNode>>,
        /// Expression under the root.
        body: Box<MathNode>,
    },
    /// Subscript and superscript. The base is an empty row for a leading script.
    Script {
        /// Base expression.
        base: Box<MathNode>,
        /// Subscript.
        sub: Option<Box<MathNode>>,
        /// Superscript.
        sup: Option<Box<MathNode>>,
    },
    /// Matched brackets. Either side may be empty for `\left.`.
    Fenced {
        /// Opening bracket.
        open: &'static str,
        /// Closing bracket.
        close: &'static str,
        /// Content.
        body: Box<MathNode>,
    },
    /// Accent, box or strike.
    Accent(AccentKind, Box<MathNode>),
    /// Small expression above another one, as on a labeled reaction arrow.
    Over {
        /// Main expression.
        base: Box<MathNode>,
        /// Expression above it.
        over: Box<MathNode>,
    },
    /// Matrix, cases or aligned steps.
    Grid(GridKind, Vec<Vec<MathNode>>),
}

impl MathNode {
    fn symbol(text: &'static str, class: SymbolClass) -> Self {
        Self::Symbol { text, class }
    }

    /// Items of a row, or the node itself as a single item.
    #[must_use]
    pub fn items(&self) -> &[MathNode] {
        match self {
            Self::Row(items) => items,
            other => std::slice::from_ref(other),
        }
    }

    /// Whether this is an empty row.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Row(items) if items.is_empty())
    }
}

/// Why a formula was not parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MathError {
    /// The source is longer than [`MAX_FORMULA_BYTES`].
    TooLong,
    /// Nesting is deeper than [`MAX_DEPTH`].
    TooDeep,
    /// A matrix has too many rows or columns.
    GridTooLarge,
    /// Command or environment outside the subset.
    Unsupported(String),
    /// Braces, scripts or environments do not match up.
    Malformed(&'static str),
}

impl fmt::Display for MathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong => write!(f, "formula is longer than {MAX_FORMULA_BYTES} bytes"),
            Self::TooDeep => write!(f, "formula is nested more than {MAX_DEPTH} levels deep"),
            Self::GridTooLarge => f.write_str("matrix is too large"),
            Self::Unsupported(name) => write!(f, "unsupported math command '{name}'"),
            Self::Malformed(what) => write!(f, "malformed formula: {what}"),
        }
    }
}

impl std::error::Error for MathError {}

/// Parses formula source without its `$` delimiters.
///
/// # Errors
///
/// Returns [`MathError`] when the source is too long, too deep, malformed, or uses a command
/// outside the supported subset.
pub fn parse_math(source: &str) -> Result<MathNode, MathError> {
    parse_with_tex(source).map(|(node, _)| node)
}

/// Parses a formula and returns it with TeX that other tools read the same way: `x^10` becomes
/// `x^{10}`, and `\ce{}` is written out.
fn parse_with_tex(source: &str) -> Result<(MathNode, String), MathError> {
    if source.len() > MAX_FORMULA_BYTES {
        return Err(MathError::TooLong);
    }
    let mut parser = Parser {
        chars: source.chars().collect(),
        pos: 0,
        depth: 0,
        upright: false,
        edits: Vec::new(),
    };
    let node = parser.parse_cells(None)?;
    if parser.pos < parser.chars.len() {
        return Err(MathError::Malformed("unmatched closing mark"));
    }
    if node.is_empty() {
        return Err(MathError::Malformed("empty formula"));
    }
    let mut tex = String::with_capacity(source.len());
    let mut at = 0usize;
    for (start, end, text) in &parser.edits {
        tex.extend(&parser.chars[at..*start]);
        tex.push_str(text);
        at = *end;
    }
    tex.extend(&parser.chars[at..]);
    Ok((node, tex))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    Brace,
    Bracket,
    Right,
    Cell,
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    depth: usize,
    upright: bool,
    /// Source ranges that other tools would read differently, with what to write instead.
    edits: Vec<(usize, usize, String)>,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.pos + ahead).copied()
    }

    fn looking_at(&self, text: &str) -> bool {
        text.chars()
            .enumerate()
            .all(|(i, c)| self.peek_at(i) == Some(c))
    }

    fn skip_spaces(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
    }

    fn enter(&mut self) -> Result<(), MathError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(MathError::TooDeep);
        }
        Ok(())
    }

    /// Name of the command at the cursor, without moving.
    fn command_name(&self) -> Option<String> {
        if self.peek() != Some('\\') {
            return None;
        }
        let first = self.peek_at(1)?;
        if !first.is_ascii_alphabetic() {
            return Some(first.to_string());
        }
        Some(
            self.chars[self.pos + 1..]
                .iter()
                .take_while(|c| c.is_ascii_alphabetic())
                .collect(),
        )
    }

    fn skip_command(&mut self, name: &str) {
        self.pos += 1 + name.chars().count();
    }

    /// Parses items until `stop` and leaves the cursor on the stopping mark.
    fn parse_row(&mut self, stop: Stop) -> Result<MathNode, MathError> {
        let entry_depth = self.depth;
        let mut items: Vec<MathNode> = Vec::new();
        let mut opens: Vec<(usize, &'static str)> = Vec::new();
        while let Some(c) = self.peek() {
            match c {
                '}' => break,
                ']' if stop == Stop::Bracket && !opens.iter().any(|(_, o)| *o == "[") => break,
                '&' if stop == Stop::Cell => break,
                '&' | '$' | '#' => return Err(MathError::Malformed("stray special character")),
                '^' | '_' => self.parse_script(&mut items)?,
                '\\' => {
                    let Some(name) = self.command_name() else {
                        return Err(MathError::Malformed("trailing backslash"));
                    };
                    if matches!(name.as_str(), "\\" | "end" | "right" | "cr") {
                        break;
                    }
                    // These change only the look. Dropping them here keeps the limits of
                    // `\sum\limits_{i}` on the sum.
                    if is_layout_only(&name) {
                        let start = self.pos;
                        self.skip_command(&name);
                        if name == "limits" || name == "nolimits" {
                            // Not every tool knows these.
                            self.edits.push((start, self.pos, String::new()));
                        }
                        continue;
                    }
                    let node = self.parse_command(&name)?;
                    self.push_item(node, &mut items, &mut opens)?;
                }
                c if c.is_whitespace() => self.pos += 1,
                _ => {
                    let node = self.parse_plain()?;
                    self.push_item(node, &mut items, &mut opens)?;
                }
            }
        }
        self.depth = entry_depth;
        if items.len() == 1 {
            return Ok(items.remove(0));
        }
        Ok(MathNode::Row(items))
    }

    /// Adds a node and folds matched brackets into [`MathNode::Fenced`].
    fn push_item(
        &mut self,
        node: MathNode,
        items: &mut Vec<MathNode>,
        opens: &mut Vec<(usize, &'static str)>,
    ) -> Result<(), MathError> {
        let MathNode::Symbol { text, class } = node else {
            items.push(node);
            return Ok(());
        };
        let is_bar = matches!(text, "|" | "‖");
        if is_bar
            && let Some((start, open)) = opens.last().copied()
            && open == text
            && start + 1 < items.len()
            && !matches!(
                items.last(),
                Some(MathNode::Symbol {
                    class: SymbolClass::Binary | SymbolClass::Relation | SymbolClass::Slash,
                    ..
                })
            )
        {
            opens.pop();
            self.fold(start, open, text, items);
            return Ok(());
        }
        if is_bar || class == SymbolClass::Open {
            self.enter()?;
            opens.push((items.len(), text));
        } else if class == SymbolClass::Close
            && let Some(at) = opens.iter().rposition(|(_, o)| !matches!(*o, "|" | "‖"))
            && bracket_partner(opens[at].1) == Some(text)
        {
            self.depth -= opens.len() - at - 1;
            opens.truncate(at + 1);
            if let Some((start, open)) = opens.pop() {
                self.fold(start, open, text, items);
            }
            return Ok(());
        }
        items.push(MathNode::Symbol { text, class });
        Ok(())
    }

    fn fold(
        &mut self,
        start: usize,
        open: &'static str,
        close: &'static str,
        items: &mut Vec<MathNode>,
    ) {
        self.depth -= 1;
        let mut body = items.split_off(start);
        body.remove(0);
        let body = if body.len() == 1 {
            body.remove(0)
        } else {
            MathNode::Row(body)
        };
        items.push(MathNode::Fenced {
            open,
            close,
            body: Box::new(body),
        });
    }

    fn parse_script(&mut self, items: &mut Vec<MathNode>) -> Result<(), MathError> {
        let is_sup = self.peek() == Some('^');
        self.pos += 1;
        let on_text = items.last().is_some_and(is_upright);
        let start = self.pos;
        let arg = Box::new(match self.take_bare_script(on_text)? {
            Some(arg) => {
                if self.pos - start > 1 {
                    let source: String = self.chars[start..self.pos].iter().collect();
                    self.edits
                        .push((start, self.pos, format!("{{{}}}", source.trim())));
                }
                arg
            }
            None => self.parse_arg()?,
        });
        let attaches = match items.last() {
            None | Some(MathNode::Space(_)) => false,
            Some(MathNode::Symbol { class, .. }) => !matches!(
                class,
                SymbolClass::Binary
                    | SymbolClass::Slash
                    | SymbolClass::Open
                    | SymbolClass::Punctuation
            ),
            Some(_) => true,
        };
        let last = if attaches { items.pop() } else { None };
        let (base, mut sub, mut sup) = match last {
            Some(MathNode::Script { base, sub, sup }) => (base, sub, sup),
            Some(other) => (Box::new(other), None, None),
            None => (Box::new(MathNode::Row(Vec::new())), None, None),
        };
        let slot = if is_sup { &mut sup } else { &mut sub };
        if slot.is_some() {
            return Err(MathError::Malformed("two scripts in the same place"));
        }
        *slot = Some(arg);
        items.push(MathNode::Script { base, sub, sup });
        Ok(())
    }

    /// Takes a script without braces. `x^10`, `x^1.5` and `x^-1` take the whole number and `e^-x`
    /// takes the letter too, which is what the writer means even though TeX would take one
    /// character. A charge on upright text, as in `\text{OH}^-`, stays a sign.
    fn take_bare_script(&mut self, on_text: bool) -> Result<Option<MathNode>, MathError> {
        let start = self.pos;
        self.skip_spaces();
        let negative = matches!(self.peek(), Some('-' | '−'));
        if negative {
            self.pos += 1;
        }
        let arg = match self.peek() {
            Some(c) if c.is_ascii_digit() => {
                let mut number = self.take_digits();
                if self.peek() == Some('.') && self.peek_at(1).is_some_and(|d| d.is_ascii_digit()) {
                    self.pos += 1;
                    number.push('.');
                    number.push_str(&self.take_digits());
                }
                MathNode::Number(number)
            }
            Some(c) if negative && !on_text && c.is_alphabetic() => {
                self.pos += 1;
                // `e^-kt` can mean two things.
                if self.peek().is_some_and(char::is_alphanumeric) {
                    return Err(MathError::Malformed("exponent without braces"));
                }
                MathNode::Ident(c.to_string())
            }
            Some('\\') if negative && !on_text => {
                if self.command_name().is_some_and(|n| greek(&n).is_some()) {
                    return Err(MathError::Malformed("exponent without braces"));
                }
                self.pos = start;
                return Ok(None);
            }
            _ => {
                self.pos = start;
                return Ok(None);
            }
        };
        Ok(Some(if negative {
            MathNode::Row(vec![MathNode::symbol("−", SymbolClass::Binary), arg])
        } else {
            arg
        }))
    }

    /// Parses one argument: a group, a command or a single character.
    fn parse_arg(&mut self) -> Result<MathNode, MathError> {
        self.skip_spaces();
        self.enter()?;
        let node = match self.peek() {
            None => return Err(MathError::Malformed("missing argument")),
            Some('{') => {
                self.pos += 1;
                let row = self.parse_row(Stop::Brace)?;
                self.expect_brace()?;
                row
            }
            Some('\\') => {
                let name = self
                    .command_name()
                    .ok_or(MathError::Malformed("trailing backslash"))?;
                if matches!(name.as_str(), "\\" | "end" | "right" | "cr") {
                    return Err(MathError::Malformed("missing argument"));
                }
                self.parse_command(&name)?
            }
            Some('}' | ']' | '&' | '^' | '_' | '$' | '#') => {
                return Err(MathError::Malformed("missing argument"));
            }
            Some(c) if c.is_ascii_digit() => {
                self.pos += 1;
                MathNode::Number(c.to_string())
            }
            Some(_) => self.parse_plain()?,
        };
        self.depth -= 1;
        Ok(node)
    }

    fn expect_brace(&mut self) -> Result<(), MathError> {
        if self.peek() == Some('}') {
            self.pos += 1;
            Ok(())
        } else {
            Err(MathError::Malformed("missing closing brace"))
        }
    }

    fn take_digits(&mut self) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek().filter(char::is_ascii_digit) {
            out.push(c);
            self.pos += 1;
        }
        out
    }

    fn take_number(&mut self) -> String {
        let digit_at =
            |p: &Self, ahead: usize| p.peek_at(ahead).is_some_and(|c| c.is_ascii_digit());
        let mut out = self.take_digits();
        loop {
            if self.peek() == Some(',') && digit_at(self, 1) {
                self.pos += 1;
            } else if self.looking_at("{,}") && digit_at(self, 3) {
                self.pos += 3;
            } else {
                break;
            }
            out.push(',');
            out.push_str(&self.take_digits());
        }
        if self.peek() == Some('.') && digit_at(self, 1) {
            self.pos += 1;
            out.push('.');
            out.push_str(&self.take_digits());
        }
        out
    }

    /// Parses one item that does not start with a backslash.
    fn parse_plain(&mut self) -> Result<MathNode, MathError> {
        let Some(c) = self.peek() else {
            return Err(MathError::Malformed("missing item"));
        };
        if c == '{' {
            self.pos += 1;
            self.enter()?;
            let row = self.parse_row(Stop::Brace)?;
            self.expect_brace()?;
            self.depth -= 1;
            return Ok(row);
        }
        if c.is_ascii_digit() || (c == '.' && self.peek_at(1).is_some_and(|d| d.is_ascii_digit())) {
            return Ok(MathNode::Number(self.take_number()));
        }
        if self.upright && c.is_alphabetic() {
            let mut run = String::new();
            while let Some(l) = self.peek().filter(|l| l.is_alphabetic()) {
                run.push(l);
                self.pos += 1;
            }
            return Ok(MathNode::Text(run));
        }
        self.pos += 1;
        if c == '%' {
            // A bare percent sign starts a comment in TeX.
            self.edits.push((self.pos - 1, self.pos, r"\%".into()));
        }
        if let Some((text, class)) = plain_symbol(c) {
            return Ok(MathNode::symbol(text, class));
        }
        if c.is_control() {
            return Err(MathError::Malformed("control character"));
        }
        if c.is_alphabetic() {
            return Ok(MathNode::Ident(c.to_string()));
        }
        Ok(MathNode::Other(c))
    }

    fn parse_command(&mut self, name: &str) -> Result<MathNode, MathError> {
        self.skip_command(name);
        if let Some((text, class)) = command_symbol(name) {
            return Ok(MathNode::symbol(text, class));
        }
        if let Some(letter) = greek(name) {
            return Ok(MathNode::Ident(letter.into()));
        }
        if let Some(func) = function_name(name) {
            return Ok(MathNode::Func(func.into()));
        }
        if let Some(kind) = accent(name) {
            return Ok(MathNode::Accent(kind, Box::new(self.parse_arg()?)));
        }
        match name {
            "," | ":" | ";" | " " | ">" | "thinspace" | "medspace" | "thickspace" => {
                Ok(MathNode::Space(false))
            }
            "quad" | "qquad" => Ok(MathNode::Space(true)),
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                let num = Box::new(self.parse_arg()?);
                Ok(MathNode::Fraction(num, Box::new(self.parse_arg()?)))
            }
            "binom" | "dbinom" | "tbinom" => {
                let top = Box::new(self.parse_arg()?);
                Ok(MathNode::Binomial(top, Box::new(self.parse_arg()?)))
            }
            "sqrt" => self.parse_root(),
            "text" | "textrm" | "textbf" | "textit" | "textnormal" | "mbox" | "textsf" => {
                Ok(MathNode::Text(self.take_text_group()?))
            }
            "operatorname" => Ok(MathNode::Func(self.take_text_group()?)),
            "mathrm" | "mathsf" | "mathit" | "mathnormal" | "rm" => self.parse_upright(name),
            "mathbf" | "boldsymbol" | "bm" => match self.parse_arg()? {
                MathNode::Ident(letter) => Ok(MathNode::Bold(letter)),
                other => Ok(other),
            },
            "mathbb" | "mathcal" | "mathscr" => {
                let letter = self.take_text_group()?;
                alphabet_letter(name, &letter)
                    .map(MathNode::Ident)
                    .ok_or_else(|| MathError::Unsupported(format!("\\{name}{{{letter}}}")))
            }
            "left" => self.parse_left_right(),
            "overset" | "stackrel" => {
                let over = Box::new(self.parse_arg()?);
                let base = Box::new(self.parse_arg()?);
                Ok(MathNode::Over { base, over })
            }
            "xrightarrow" => Ok(MathNode::Over {
                over: Box::new(self.parse_arg()?),
                base: Box::new(MathNode::symbol("→", SymbolClass::Relation)),
            }),
            "pmod" => {
                let modulus = self.parse_arg()?;
                Ok(MathNode::Row(vec![
                    MathNode::Space(false),
                    MathNode::Fenced {
                        open: "(",
                        close: ")",
                        body: Box::new(MathNode::Row(vec![MathNode::Func("mod".into()), modulus])),
                    },
                ]))
            }
            "tag" => Ok(MathNode::Text(format!(" ({})", self.take_text_group()?))),
            "not" => self.parse_not(),
            "ce" => {
                let start = self.pos - 1 - name.len();
                let source = self.take_raw_group()?;
                let (node, tex) = parse_chemistry(&source)?;
                self.edits.push((start, self.pos, tex));
                Ok(node)
            }
            "begin" => self.parse_environment(),
            _ => Err(MathError::Unsupported(format!("\\{name}"))),
        }
    }

    fn parse_not(&mut self) -> Result<MathNode, MathError> {
        self.skip_spaces();
        let target = if self.peek() == Some('\\') {
            let name = self.command_name().unwrap_or_default();
            self.skip_command(&name);
            name
        } else {
            let c = self.peek().map_or_default(String::from);
            self.pos += 1;
            c
        };
        let text = match target.as_str() {
            "=" => "≠",
            "in" => "∉",
            "equiv" => "≢",
            "subset" => "⊄",
            "<" => "≮",
            ">" => "≯",
            _ => return Err(MathError::Unsupported(format!("\\not {target}"))),
        };
        Ok(MathNode::symbol(text, SymbolClass::Relation))
    }

    fn parse_root(&mut self) -> Result<MathNode, MathError> {
        self.skip_spaces();
        let index = if self.peek() == Some('[') {
            self.pos += 1;
            self.enter()?;
            let row = self.parse_row(Stop::Bracket)?;
            if self.peek() != Some(']') {
                return Err(MathError::Malformed("missing closing bracket"));
            }
            self.pos += 1;
            self.depth -= 1;
            (!row.is_empty()).then(|| Box::new(row))
        } else {
            None
        };
        Ok(MathNode::Root {
            index,
            body: Box::new(self.parse_arg()?),
        })
    }

    fn parse_upright(&mut self, name: &str) -> Result<MathNode, MathError> {
        if name == "rm" {
            return Err(MathError::Unsupported("\\rm".into()));
        }
        let before = self.upright;
        self.upright = name != "mathit" && name != "mathnormal";
        let node = self.parse_arg();
        self.upright = before;
        node
    }

    fn parse_left_right(&mut self) -> Result<MathNode, MathError> {
        self.enter()?;
        let open = self.take_delimiter()?;
        let body = self.parse_row(Stop::Right)?;
        if self.command_name().as_deref() != Some("right") {
            return Err(MathError::Malformed("\\left without \\right"));
        }
        self.skip_command("right");
        let close = self.take_delimiter()?;
        self.depth -= 1;
        Ok(MathNode::Fenced {
            open,
            close,
            body: Box::new(body),
        })
    }

    fn take_delimiter(&mut self) -> Result<&'static str, MathError> {
        self.skip_spaces();
        let bad = MathError::Malformed("unknown bracket after \\left or \\right");
        if self.peek() == Some('\\') {
            let name = self.command_name().ok_or(bad.clone())?;
            self.skip_command(&name);
            return match command_symbol(&name) {
                Some((text, SymbolClass::Open | SymbolClass::Close) | (text @ ("|" | "‖"), _)) => {
                    Ok(text)
                }
                _ => Err(bad),
            };
        }
        let c = self.peek().ok_or(bad.clone())?;
        self.pos += 1;
        match c {
            '.' => Ok(""),
            '(' => Ok("("),
            ')' => Ok(")"),
            '[' => Ok("["),
            ']' => Ok("]"),
            '|' => Ok("|"),
            '/' => Ok("/"),
            '<' => Ok("⟨"),
            '>' => Ok("⟩"),
            _ => Err(bad),
        }
    }

    /// Source between balanced braces, unchanged.
    fn take_raw_group(&mut self) -> Result<String, MathError> {
        self.skip_spaces();
        if self.peek() != Some('{') {
            return Err(MathError::Malformed("missing text group"));
        }
        self.pos += 1;
        let mut level = 0usize;
        let mut out = String::new();
        while let Some(c) = self.peek() {
            self.pos += 1;
            match c {
                '\\' => {
                    out.push(c);
                    if let Some(next) = self.peek() {
                        out.push(next);
                        self.pos += 1;
                    }
                    continue;
                }
                '{' => level += 1,
                '}' if level == 0 => return Ok(out),
                '}' => level -= 1,
                _ => {}
            }
            out.push(c);
        }
        Err(MathError::Malformed("missing closing brace"))
    }

    fn take_text_group(&mut self) -> Result<String, MathError> {
        let raw = self.take_raw_group()?;
        let mut out = String::with_capacity(raw.len());
        let mut chars = raw.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.next() {
                    Some(e @ ('%' | '$' | '&' | '_' | '#' | '{' | '}' | ' ')) => out.push(e),
                    Some(',' | ';') => out.push(' '),
                    _ => return Err(MathError::Unsupported("command inside \\text".into())),
                },
                '$' => return Err(MathError::Malformed("dollar sign inside \\text")),
                '{' | '}' => {}
                '~' => out.push(' '),
                c if c.is_whitespace() => out.push(' '),
                c if c.is_control() => return Err(MathError::Malformed("control character")),
                c => out.push(c),
            }
        }
        Ok(out)
    }

    fn parse_environment(&mut self) -> Result<MathNode, MathError> {
        let name = self.take_raw_group()?;
        let (o, c) = match name.as_str() {
            "pmatrix" => ("(", ")"),
            "bmatrix" => ("[", "]"),
            "Bmatrix" => ("{", "}"),
            "vmatrix" => ("|", "|"),
            "Vmatrix" => ("‖", "‖"),
            _ => ("", ""),
        };
        let kind = match name.as_str() {
            "matrix" | "smallmatrix" | "array" | "pmatrix" | "bmatrix" | "Bmatrix" | "vmatrix"
            | "Vmatrix" => GridKind::Matrix { open: o, close: c },
            "cases" => GridKind::Cases,
            "aligned" | "align" | "align*" | "split" | "gather" | "gather*" | "gathered"
            | "equation" | "equation*" | "eqnarray" | "eqnarray*" => GridKind::Aligned,
            _ => return Err(MathError::Unsupported(format!("\\begin{{{name}}}"))),
        };
        if name == "array" {
            let columns = self.take_raw_group()?;
            if !columns.chars().all(|c| matches!(c, 'l' | 'c' | 'r' | ' ')) {
                return Err(MathError::Unsupported("array with rules".into()));
            }
        }
        self.enter()?;
        let node = self.parse_cells(Some(kind))?;
        if self.command_name().as_deref() != Some("end") {
            return Err(MathError::Malformed("\\begin without \\end"));
        }
        self.skip_command("end");
        if self.take_raw_group()? != name {
            return Err(MathError::Malformed("\\begin and \\end do not match"));
        }
        self.depth -= 1;
        Ok(node)
    }

    /// Parses rows and cells. Without an environment, one row with one cell is returned as is.
    fn parse_cells(&mut self, kind: Option<GridKind>) -> Result<MathNode, MathError> {
        let mut rows: Vec<Vec<MathNode>> = vec![Vec::new()];
        loop {
            let cell = self.parse_row(Stop::Cell)?;
            let row_count = rows.len();
            let Some(row) = rows.last_mut() else {
                return Err(MathError::Malformed("no rows"));
            };
            row.push(cell);
            if row.len() > MAX_GRID_COLS || row_count > MAX_GRID_ROWS {
                return Err(MathError::GridTooLarge);
            }
            if self.peek() == Some('&') {
                if kind.is_none() {
                    return Err(MathError::Malformed("& outside a matrix"));
                }
                self.pos += 1;
            } else if let Some(name @ ("\\" | "cr")) = self.command_name().as_deref() {
                self.skip_command(name);
                self.skip_row_gap();
                rows.push(Vec::new());
            } else {
                break;
            }
        }
        if rows.len() > 1
            && rows
                .last()
                .is_some_and(|r| r.iter().all(MathNode::is_empty))
        {
            rows.pop();
        }
        match kind {
            None if rows.len() == 1 && rows[0].len() == 1 => Ok(rows.remove(0).remove(0)),
            None => Ok(MathNode::Grid(GridKind::Aligned, rows)),
            Some(kind) => Ok(MathNode::Grid(kind, rows)),
        }
    }

    /// Skips the optional gap in `\\[4pt]`, and nothing else in brackets.
    fn skip_row_gap(&mut self) {
        if self.peek() != Some('[') {
            return;
        }
        let inner: String = self.chars[self.pos + 1..]
            .iter()
            .take(12)
            .take_while(|c| **c != ']')
            .collect();
        let number = inner.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        let unit = &inner[number.len()..];
        if matches!(unit, "pt" | "em" | "ex" | "mm" | "cm") && number.trim().parse::<f32>().is_ok()
        {
            self.pos += inner.chars().count() + 2;
        }
    }
}

/// TeX for a sign that stands right after an atom. It is a charge only at the end of a species,
/// and a minus between two atoms is a bond.
fn chemistry_sign(sign: char, rest: &[char]) -> Result<String, MathError> {
    let after: String = rest.iter().take(4).collect();
    let ends = after.is_empty()
        || after.starts_with(|c: char| c.is_whitespace() || matches!(c, ')' | ']'))
        || ["(aq)", "(s)", "(l)", "(g)", "->", "<-", "<=>"]
            .iter()
            .any(|end| after.starts_with(end));
    if ends {
        Ok(format!("^{{{sign}}}"))
    } else if sign == '-'
        && after.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '(' | '['))
    {
        Ok(BOND.to_string())
    } else {
        Err(MathError::Unsupported("\\ce charge".into()))
    }
}

/// Parses the everyday part of `\ce{...}`: formulas, counts, charges, states and arrows.
///
/// Returns the formula and the plain TeX for it.
fn parse_chemistry(source: &str) -> Result<(MathNode, String), MathError> {
    let chars: Vec<char> = source.trim().chars().collect();
    let mut latex = String::new();
    let mut i = 0usize;
    let rest_starts = |i: usize, text: &str| {
        text.chars()
            .enumerate()
            .all(|(k, c)| chars.get(i + k) == Some(&c))
    };
    while let Some(&c) = chars.get(i) {
        let after_atom =
            i > 0 && (chars[i - 1].is_alphabetic() || matches!(chars[i - 1], ')' | ']'));
        if let Some((arrow, command)) = [
            ("<=>", r"\rightleftharpoons "),
            ("<->", r"\leftrightarrow "),
            ("->", r"\rightarrow "),
            ("<-", r"\leftarrow "),
        ]
        .into_iter()
        .find(|(arrow, _)| rest_starts(i, arrow))
        {
            latex.push_str(command);
            i += arrow.len();
            continue;
        }
        match c {
            c if c.is_ascii_alphabetic() => {
                let start = i;
                while chars.get(i).is_some_and(char::is_ascii_alphabetic) {
                    i += 1;
                }
                latex.push_str(r"\text{");
                latex.extend(&chars[start..i]);
                latex.push('}');
                continue;
            }
            c if c.is_ascii_digit() => {
                let start = i;
                while chars.get(i).is_some_and(char::is_ascii_digit) {
                    i += 1;
                }
                if after_atom {
                    latex.push('_');
                }
                latex.push('{');
                latex.extend(&chars[start..i]);
                latex.push('}');
                continue;
            }
            '+' | '-' if i > 0 && !chars[i - 1].is_whitespace() => {
                latex.push_str(&chemistry_sign(c, &chars[i + 1..])?);
            }
            '^' | '_' => {
                latex.push(c);
                i += 1;
                let braced = chars.get(i) == Some(&'{');
                if braced {
                    i += 1;
                }
                latex.push('{');
                while let Some(s) = chars
                    .get(i)
                    .filter(|s| s.is_ascii_alphanumeric() || matches!(s, '+' | '-'))
                {
                    latex.push(*s);
                    i += 1;
                }
                latex.push('}');
                if braced {
                    if chars.get(i) != Some(&'}') {
                        return Err(MathError::Unsupported("\\ce script".into()));
                    }
                    i += 1;
                }
                continue;
            }
            '+' | '(' | ')' | '[' | ']' => latex.push(c),
            ' ' => latex.push(' '),
            other => return Err(MathError::Unsupported(format!("\\ce with '{other}'"))),
        }
        i += 1;
    }
    let (node, tex) = parse_with_tex(&latex)?;
    Ok((node, tex.replace(BOND, r"\text{-}").trim_end().to_owned()))
}

/// Whether the item is upright text such as `\text{OH}`, with or without scripts.
fn is_upright(node: &MathNode) -> bool {
    match node {
        MathNode::Text(_) => true,
        MathNode::Script { base, .. } => is_upright(base),
        _ => false,
    }
}

/// Unicode hyphen that stands for a single bond between two atoms.
const BOND: char = '\u{2010}';

/// Commands that only change size or placement.
fn is_layout_only(name: &str) -> bool {
    matches!(
        name,
        "!" | "displaystyle"
            | "textstyle"
            | "scriptstyle"
            | "limits"
            | "nolimits"
            | "nonumber"
            | "notag"
            | "middle"
            | "big"
            | "Big"
            | "bigg"
            | "Bigg"
            | "bigl"
            | "bigr"
            | "Bigl"
            | "Bigr"
            | "biggl"
            | "biggr"
    )
}

fn bracket_partner(open: &str) -> Option<&'static str> {
    Some(match open {
        "(" => ")",
        "[" => "]",
        "{" => "}",
        "⟨" => "⟩",
        "⌊" => "⌋",
        "⌈" => "⌉",
        _ => return None,
    })
}

fn plain_symbol(c: char) -> Option<(&'static str, SymbolClass)> {
    use SymbolClass::{
        Binary, Close, Large, Open, Ordinary, Postfix, Punctuation, Relation, Slash,
    };
    Some(match c {
        '+' => ("+", Binary),
        '-' | '−' => ("−", Binary),
        '*' => ("∗", Binary),
        '×' => ("×", Binary),
        '÷' => ("÷", Binary),
        '·' | '⋅' => ("·", Binary),
        BOND => ("-", Ordinary),
        '±' => ("±", Binary),
        '/' => ("/", Slash),
        '=' => ("=", Relation),
        '<' => ("<", Relation),
        '>' => (">", Relation),
        '≤' => ("≤", Relation),
        '≥' => ("≥", Relation),
        '≠' => ("≠", Relation),
        '≈' => ("≈", Relation),
        '→' => ("→", Relation),
        '⇌' => ("⇌", Relation),
        '(' => ("(", Open),
        ')' => (")", Close),
        '[' => ("[", Open),
        ']' => ("]", Close),
        '|' => ("|", Ordinary),
        ',' => (",", Punctuation),
        ';' => (";", Punctuation),
        ':' => (":", Ordinary),
        '.' => (".", Ordinary),
        '!' => ("!", Postfix),
        '%' => ("%", Postfix),
        '°' => ("°", Postfix),
        '\'' | '′' | '’' => ("′", Postfix),
        '~' => ("\u{a0}", Ordinary),
        '∞' => ("∞", Ordinary),
        '∑' => ("∑", Large),
        '∫' => ("∫", Large),
        _ => return None,
    })
}

#[allow(clippy::too_many_lines)]
fn command_symbol(name: &str) -> Option<(&'static str, SymbolClass)> {
    use SymbolClass::{Binary, Close, Large, Open, Ordinary, Postfix, Relation};
    Some(match name {
        "times" => ("×", Binary),
        "cdot" => ("·", Binary),
        "div" => ("÷", Binary),
        "pm" => ("±", Binary),
        "mp" => ("∓", Binary),
        "ast" => ("∗", Binary),
        "circ" => ("∘", Binary),
        "cup" => ("∪", Binary),
        "cap" => ("∩", Binary),
        "setminus" => ("∖", Binary),
        "land" | "wedge" => ("∧", Binary),
        "lor" | "vee" => ("∨", Binary),
        "oplus" => ("⊕", Binary),
        "otimes" => ("⊗", Binary),
        "le" | "leq" | "leqslant" => ("≤", Relation),
        "ge" | "geq" | "geqslant" => ("≥", Relation),
        "lt" => ("<", Relation),
        "gt" => (">", Relation),
        "ll" => ("≪", Relation),
        "gg" => ("≫", Relation),
        "ne" | "neq" => ("≠", Relation),
        "approx" => ("≈", Relation),
        "equiv" => ("≡", Relation),
        "cong" => ("≅", Relation),
        "sim" => ("∼", Relation),
        "simeq" => ("≃", Relation),
        "propto" => ("∝", Relation),
        "in" => ("∈", Relation),
        "notin" => ("∉", Relation),
        "ni" => ("∋", Relation),
        "subset" => ("⊂", Relation),
        "subseteq" => ("⊆", Relation),
        "supset" => ("⊃", Relation),
        "supseteq" => ("⊇", Relation),
        "parallel" => ("∥", Relation),
        "perp" => ("⊥", Relation),
        "mid" => ("∣", Relation),
        "to" | "rightarrow" | "longrightarrow" => ("→", Relation),
        "leftarrow" | "gets" => ("←", Relation),
        "leftrightarrow" => ("↔", Relation),
        "Rightarrow" | "implies" | "Longrightarrow" => ("⇒", Relation),
        "Leftarrow" => ("⇐", Relation),
        "Leftrightarrow" | "iff" => ("⇔", Relation),
        "rightleftharpoons" | "leftrightharpoons" => ("⇌", Relation),
        "mapsto" => ("↦", Relation),
        "uparrow" => ("↑", Ordinary),
        "downarrow" => ("↓", Ordinary),
        "infty" => ("∞", Ordinary),
        "partial" => ("∂", Ordinary),
        "nabla" => ("∇", Ordinary),
        "forall" => ("∀", Ordinary),
        "exists" => ("∃", Ordinary),
        "neg" | "lnot" => ("¬", Ordinary),
        "emptyset" | "varnothing" => ("∅", Ordinary),
        "angle" => ("∠", Ordinary),
        "triangle" => ("△", Ordinary),
        "therefore" => ("∴", Ordinary),
        "because" => ("∵", Ordinary),
        "hbar" => ("ℏ", Ordinary),
        "ell" => ("ℓ", Ordinary),
        "checkmark" => ("✓", Ordinary),
        "square" | "Box" => ("□", Ordinary),
        "ldots" | "dots" | "dotsc" | "dotsb" => ("…", Ordinary),
        "cdots" => ("⋯", Ordinary),
        "vdots" => ("⋮", Ordinary),
        "ddots" => ("⋱", Ordinary),
        "colon" => (":", Ordinary),
        "$" => ("$", Ordinary),
        "&" => ("&", Ordinary),
        "#" => ("#", Ordinary),
        "_" => ("_", Ordinary),
        "|" | "Vert" | "lVert" | "rVert" => ("‖", Ordinary),
        "vert" | "lvert" | "rvert" => ("|", Ordinary),
        "%" => ("%", Postfix),
        "degree" => ("°", Postfix),
        "prime" => ("′", Postfix),
        "{" | "lbrace" => ("{", Open),
        "}" | "rbrace" => ("}", Close),
        "langle" => ("⟨", Open),
        "rangle" => ("⟩", Close),
        "lfloor" => ("⌊", Open),
        "rfloor" => ("⌋", Close),
        "lceil" => ("⌈", Open),
        "rceil" => ("⌉", Close),
        "sum" => ("∑", Large),
        "prod" => ("∏", Large),
        "int" => ("∫", Large),
        "iint" => ("∬", Large),
        "oint" => ("∮", Large),
        "bigcup" => ("⋃", Large),
        "bigcap" => ("⋂", Large),
        _ => return None,
    })
}

const GREEK: [(&str, &str); 40] = [
    ("alpha", "α"),
    ("beta", "β"),
    ("gamma", "γ"),
    ("delta", "δ"),
    ("epsilon", "ϵ"),
    ("varepsilon", "ε"),
    ("zeta", "ζ"),
    ("eta", "η"),
    ("theta", "θ"),
    ("vartheta", "ϑ"),
    ("iota", "ι"),
    ("kappa", "κ"),
    ("lambda", "λ"),
    ("mu", "μ"),
    ("nu", "ν"),
    ("xi", "ξ"),
    ("omicron", "ο"),
    ("pi", "π"),
    ("varpi", "ϖ"),
    ("rho", "ρ"),
    ("varrho", "ϱ"),
    ("sigma", "σ"),
    ("varsigma", "ς"),
    ("tau", "τ"),
    ("upsilon", "υ"),
    ("phi", "ϕ"),
    ("varphi", "φ"),
    ("chi", "χ"),
    ("psi", "ψ"),
    ("omega", "ω"),
    ("Gamma", "Γ"),
    ("Delta", "Δ"),
    ("Theta", "Θ"),
    ("Lambda", "Λ"),
    ("Xi", "Ξ"),
    ("Pi", "Π"),
    ("Sigma", "Σ"),
    ("Phi", "Φ"),
    ("Psi", "Ψ"),
    ("Omega", "Ω"),
];

fn greek(name: &str) -> Option<&'static str> {
    GREEK.iter().find(|(n, _)| *n == name).map(|(_, l)| *l)
}

fn function_name(name: &str) -> Option<&'static str> {
    const NAMES: [&str; 30] = [
        "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh",
        "tanh", "log", "ln", "lg", "exp", "lim", "max", "min", "sup", "inf", "gcd", "det", "dim",
        "ker", "deg", "arg", "Pr", "hom", "mod",
    ];
    let name = if name == "bmod" { "mod" } else { name };
    NAMES.iter().find(|n| **n == name).copied()
}

fn accent(name: &str) -> Option<AccentKind> {
    Some(match name {
        "bar" | "overline" => AccentKind::Bar,
        "vec" | "overrightarrow" => AccentKind::Vector,
        "hat" | "widehat" => AccentKind::Hat,
        "tilde" | "widetilde" => AccentKind::Tilde,
        "dot" => AccentKind::Dot,
        "ddot" => AccentKind::DoubleDot,
        "underline" => AccentKind::Underline,
        "boxed" | "fbox" => AccentKind::Boxed,
        "cancel" | "bcancel" => AccentKind::Cancel,
        _ => return None,
    })
}

fn alphabet_letter(style: &str, letter: &str) -> Option<String> {
    let mut chars = letter.chars();
    let c = chars.next().filter(char::is_ascii_uppercase)?;
    if chars.next().is_some() {
        return None;
    }
    let special = if style == "mathbb" {
        match c {
            'C' => Some('ℂ'),
            'H' => Some('ℍ'),
            'N' => Some('ℕ'),
            'P' => Some('ℙ'),
            'Q' => Some('ℚ'),
            'R' => Some('ℝ'),
            'Z' => Some('ℤ'),
            _ => None,
        }
    } else {
        match c {
            'B' => Some('ℬ'),
            'E' => Some('ℰ'),
            'F' => Some('ℱ'),
            'H' => Some('ℋ'),
            'I' => Some('ℐ'),
            'L' => Some('ℒ'),
            'M' => Some('ℳ'),
            'R' => Some('ℛ'),
            _ => None,
        }
    };
    let first = if style == "mathbb" {
        0x1_D538
    } else {
        0x1_D49C
    };
    special
        .or_else(|| char::from_u32(first + (c as u32 - 'A' as u32)))
        .map(String::from)
}

#[cfg(test)]
mod regression_tests;
#[cfg(test)]
mod tests;
