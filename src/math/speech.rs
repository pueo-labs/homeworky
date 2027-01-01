//! Words for a parsed formula, used by read-aloud.
//!
//! Grouping is spoken ("the fraction ... end fraction"), so a listener can tell `(a+b)/c`
//! from `a + b/c`.

use super::text::{Role, joined_cells, neighbors, role};
use super::{AccentKind, GREEK, GridKind, MathNode};

impl MathNode {
    /// Renders the formula as words.
    #[must_use]
    pub fn to_speech(&self) -> String {
        let words = speak_row(self.items());
        words.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

fn speak_row(items: &[MathNode]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < items.len() {
        // Four or more letters in a row are a word such as "Area", not a product.
        let letters = items[i..]
            .iter()
            .take_while(|n| matches!(n, MathNode::Ident(t) if t.is_ascii()))
            .count();
        if letters >= 4 {
            out.push(
                items[i..i + letters]
                    .iter()
                    .map(|n| if let MathNode::Ident(t) = n { t } else { "" })
                    .collect(),
            );
            i += letters;
            continue;
        }
        let (prev, _) = neighbors(items, i);
        if role(&items[i]) == Role::Punctuation {
            if let Some(last) = out.last_mut() {
                last.push(',');
            }
        } else {
            let sign = !prev.ends_operand();
            let mixed = i > 0
                && matches!(items[i - 1], MathNode::Number(_))
                && matches!(&items[i], MathNode::Fraction(n, d)
                    if matches!((&**n, &**d), (MathNode::Number(_), MathNode::Number(_))));
            if mixed {
                out.push("and".into());
            }
            out.push(speak_node(&items[i], sign));
        }
        i += 1;
    }
    out.join(" ")
}

fn speak(node: &MathNode) -> String {
    speak_row(node.items())
}

fn speak_node(node: &MathNode, sign: bool) -> String {
    match node {
        MathNode::Row(items) => speak_row(items),
        MathNode::Number(t) | MathNode::Text(t) => t.clone(),
        MathNode::Ident(t) | MathNode::Bold(t) => letter_name(t),
        MathNode::Symbol { text, .. } => symbol_name(text, sign),
        MathNode::Other(c) => c.to_string(),
        MathNode::Func(name) => function_words(name).to_owned(),
        MathNode::Space(_) => String::new(),
        MathNode::Fraction(num, den) => {
            let (n, d) = (speak(num), speak(den));
            if num.items().len() <= 1 && den.items().len() <= 1 && !nested(num) && !nested(den) {
                format!("{n} over {d}")
            } else {
                format!("the fraction {n}, over {d}, end fraction")
            }
        }
        MathNode::Binomial(n, k) => format!("{} choose {}", speak(n), speak(k)),
        MathNode::Root { index, body } => {
            let name = match index.as_deref() {
                None => "the square root of".to_owned(),
                Some(MathNode::Number(n)) if n == "3" => "the cube root of".to_owned(),
                Some(other) => format!("the root with index {} of", speak(other)),
            };
            if body.items().len() <= 1 && !nested(body) {
                format!("{name} {}", speak(body))
            } else {
                format!("{name} {}, end root", speak(body))
            }
        }
        MathNode::Script { base, sub, sup } => speak_script(base, sub.as_deref(), sup.as_deref()),
        MathNode::Fenced { open, close, body } => match (*open, *close) {
            ("|", "|") => format!("the absolute value of {}, end absolute value", speak(body)),
            _ => format!(
                "{} {} {}",
                bracket_name(open),
                speak(body),
                bracket_name(close)
            ),
        },
        MathNode::Accent(kind, body) => {
            let mark = match kind {
                AccentKind::Boxed | AccentKind::Cancel => "",
                AccentKind::Bar => "bar",
                AccentKind::Underline => "underlined",
                AccentKind::Vector => "vector",
                AccentKind::Hat => "hat",
                AccentKind::Tilde => "tilde",
                AccentKind::Dot => "dot",
                AccentKind::DoubleDot => "double dot",
            };
            format!("{} {mark}", speak(body))
        }
        MathNode::Over { base, over } => {
            format!("{} with {} above", speak_node(base, false), speak(over))
        }
        MathNode::Grid(GridKind::Aligned, rows) => rows
            .iter()
            .map(|cells| speak_row(&joined_cells(cells)))
            .filter(|r| !r.trim().is_empty())
            .collect::<Vec<_>>()
            .join("; then "),
        MathNode::Grid(kind, rows) => {
            let (name, row_name) = if *kind == GridKind::Cases {
                ("by cases", "case")
            } else {
                ("matrix", "row")
            };
            let rows: Vec<String> = rows
                .iter()
                .enumerate()
                .map(|(i, cells)| {
                    let cells: Vec<String> = cells.iter().map(speak).collect();
                    format!("{row_name} {}, {}", i + 1, cells.join(", "))
                })
                .collect();
            format!("{name}, {}, end", rows.join("; "))
        }
    }
}

/// Whether a single item has inner structure that needs a spoken end.
fn nested(node: &MathNode) -> bool {
    matches!(
        node.items(),
        [MathNode::Fraction(..) | MathNode::Root { .. } | MathNode::Grid(..)]
    )
}

fn speak_script(base: &MathNode, sub: Option<&MathNode>, sup: Option<&MathNode>) -> String {
    let from_to = role(base) == Role::Large;
    if matches!(base, MathNode::Func(name) if name == "lim")
        && let Some(sub) = sub
    {
        let target = speak(sub).replace("goes to", "approaches");
        return format!("the limit as {target} of");
    }
    let mut out = if base.is_empty() {
        String::new()
    } else {
        speak(base)
    };
    if from_to {
        out = out.trim_end_matches(" of").to_owned();
    }
    if let Some(sub) = sub {
        let link = if from_to { "from" } else { "sub" };
        out = format!("{out} {link} {}", speak(sub));
    }
    if let Some(sup) = sup {
        let text = speak(sup);
        let suffix = match sup {
            _ if from_to => format!("to {text} of"),
            MathNode::Number(n) if n == "2" => "squared".into(),
            MathNode::Number(n) if n == "3" => "cubed".into(),
            MathNode::Symbol { text: "∘", .. } => "degrees".into(),
            MathNode::Symbol { text: "+", .. } => "plus charge".into(),
            MathNode::Symbol { text: "−", .. } => "minus charge".into(),
            MathNode::Symbol { .. } => text,
            other if other.items().len() <= 1 && !nested(other) => format!("to the power {text}"),
            _ => format!("to the power {text}, end power"),
        };
        out = format!("{out} {suffix}");
    } else if from_to {
        out.push_str(" of");
    }
    out
}

fn letter_name(text: &str) -> String {
    GREEK
        .iter()
        .find(|(_, letter)| *letter == text)
        .map_or_else(
            || text.to_owned(),
            |(name, _)| name.trim_start_matches("var").to_lowercase(),
        )
}

fn function_words(name: &str) -> &str {
    match name {
        "sin" => "sine",
        "cos" => "cosine",
        "tan" => "tangent",
        "log" => "log",
        "ln" => "natural log",
        "lim" => "the limit of",
        other => other,
    }
}

fn bracket_name(text: &str) -> &'static str {
    match text {
        "(" => "open parenthesis",
        ")" => "close parenthesis",
        "[" => "open bracket",
        "]" => "close bracket",
        "{" => "open brace",
        "}" => "close brace",
        "⟨" => "open angle bracket",
        "⟩" => "close angle bracket",
        "⌊" => "the floor of",
        "⌋" => "end floor",
        "⌈" => "the ceiling of",
        "⌉" => "end ceiling",
        "|" | "‖" => "bar",
        _ => "",
    }
}

fn symbol_name(text: &str, sign: bool) -> String {
    match text {
        "+" if sign => "positive",
        "+" => "plus",
        "−" if sign => "negative",
        "−" => "minus",
        "×" | "·" | "∗" => "times",
        "÷" | "/" => "divided by",
        "±" => "plus or minus",
        "∓" => "minus or plus",
        "=" => "equals",
        "≠" => "does not equal",
        "<" => "is less than",
        ">" => "is greater than",
        "≤" => "is less than or equal to",
        "≥" => "is greater than or equal to",
        "≈" => "is approximately equal to",
        "≡" => "is congruent to",
        "∼" => "is similar to",
        "≅" => "is congruent to",
        "∝" => "is proportional to",
        "→" => "goes to",
        "⇌" => "is in equilibrium with",
        "⇒" => "implies",
        "⇔" => "if and only if",
        "∈" => "is in",
        "∉" => "is not in",
        "⊂" | "⊆" => "is a subset of",
        "∪" => "union",
        "∩" => "intersect",
        "∞" => "infinity",
        "∂" => "partial",
        "∇" => "del",
        "∀" => "for all",
        "∃" => "there exists",
        "∅" => "the empty set",
        "∠" => "angle",
        "△" => "triangle",
        "∴" => "therefore",
        "∑" => "the sum of",
        "∏" => "the product of",
        "∫" => "the integral of",
        "∬" => "the double integral of",
        "∮" => "the closed integral of",
        "!" => "factorial",
        "%" => "percent",
        "°" => "degrees",
        "′" => "prime",
        "…" | "⋯" => "and so on",
        ":" => "colon",
        "$" => "dollars",
        other => {
            let bracket = bracket_name(other);
            return if bracket.is_empty() { other } else { bracket }.to_owned();
        }
    }
    .to_owned()
}
