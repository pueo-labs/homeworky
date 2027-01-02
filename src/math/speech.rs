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
            let arrow = matches!(
                visible_before(items, i),
                Some(MathNode::Symbol { text: "→", .. })
            );
            match side_of(&items[i]) {
                // `x → 0^+` outside a limit.
                Some((value @ MathNode::Number(_), side)) if arrow => {
                    out.push(format!("{} {side}", speak(value)));
                }
                _ => out.push(speak_node(&items[i], sign)),
            }
        }
        i += 1;
    }
    out.join(" ")
}

fn visible_before(items: &[MathNode], at: usize) -> Option<&MathNode> {
    items[..at]
        .iter()
        .rev()
        .find(|n| !matches!(role(n), Role::Space | Role::Empty))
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
        MathNode::Other(c) => symbol_name(c.encode_utf8(&mut [0; 4]), sign),
        MathNode::Func(name) => function_words(name).to_owned(),
        MathNode::Space(_) => String::new(),
        MathNode::Fraction(num, den) => {
            let (n, d) = (speak(num), speak(den));
            if is_atom(num) && is_atom(den) {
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
            if is_atom(body) {
                format!("{name} {}", speak(body))
            } else {
                format!("{name} {}, end root", speak(body))
            }
        }
        MathNode::Script { base, sub, sup } => speak_script(base, sub.as_deref(), sup.as_deref()),
        MathNode::Fenced { open, close, body } => match (*open, *close) {
            ("|", "|") => format!("the absolute value of {}, end absolute value", speak(body)),
            ("‖", "‖") => format!("the norm of {}, end norm", speak(body)),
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
            if mark.is_empty() || is_atom(body) {
                format!("{} {mark}", speak(body))
            } else {
                format!("{mark} over {}, end {mark}", speak(body))
            }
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
            let (name, row_name) = match kind {
                GridKind::Cases => ("by cases", "case"),
                GridKind::Matrix { open: "|", .. } => ("determinant", "row"),
                GridKind::Matrix { open: "‖", .. } => ("norm of the matrix", "row"),
                _ => ("matrix", "row"),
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

/// Whether the node is one thing to say, so a listener cannot mistake where it ends.
fn is_atom(node: &MathNode) -> bool {
    matches!(
        node,
        MathNode::Number(_)
            | MathNode::Ident(_)
            | MathNode::Bold(_)
            | MathNode::Text(_)
            | MathNode::Func(_)
            | MathNode::Symbol { .. }
    ) || matches!(node, MathNode::Row(items) if matches!(items.as_slice(), [only] if is_atom(only)))
}

/// `from the right` when the node is a value such as `0^+`.
fn side_of(node: &MathNode) -> Option<(&MathNode, &'static str)> {
    let MathNode::Script {
        base,
        sub: None,
        sup: Some(sup),
    } = node
    else {
        return None;
    };
    match &**sup {
        MathNode::Symbol { text: "+", .. } => Some((base, "from the right")),
        MathNode::Symbol { text: "−", .. } => Some((base, "from the left")),
        _ => None,
    }
}

/// Target of a limit, where `a^+` is a side and not a charge.
fn speak_target(sub: &MathNode) -> String {
    let text = match sub.items() {
        [before @ .., last] if let Some((value, side)) = side_of(last) => {
            format!("{} {} {side}", speak_row(before), speak(value))
        }
        items => speak_row(items),
    };
    text.replace("goes to", "approaches")
}

/// Words for what a script stands on.
fn speak_base(base: &MathNode) -> String {
    match base {
        MathNode::Root { body, .. } if is_atom(body) => format!("{}, end root", speak(base)),
        MathNode::Fraction(..) | MathNode::Script { .. } | MathNode::Binomial(..) => {
            format!("open parenthesis {} close parenthesis", speak(base))
        }
        MathNode::Row(items) if items.len() > 1 => {
            format!("open parenthesis {} close parenthesis", speak(base))
        }
        _ => speak(base),
    }
}

/// Whether a raised sign on this base is an electric charge.
fn is_species(base: &MathNode) -> bool {
    match base {
        MathNode::Text(_) => true,
        MathNode::Script { base, .. } => is_species(base),
        MathNode::Fenced { body, .. } => body.items().iter().any(is_species),
        _ => false,
    }
}

fn speak_script(base: &MathNode, sub: Option<&MathNode>, sup: Option<&MathNode>) -> String {
    let from_to = role(base) == Role::Large;
    if matches!(base, MathNode::Func(name) if name == "lim")
        && let Some(sub) = sub
    {
        return format!("the limit as {} of", speak_target(sub));
    }
    let mut out = speak_base(base);
    if from_to {
        out = out.trim_end_matches(" of").to_owned();
    }
    if let Some(sub) = sub {
        let text = speak(sub);
        out = match (from_to, is_atom(sub)) {
            (true, _) => format!("{out} from {text}"),
            (false, true) => format!("{out} sub {text}"),
            (false, false) => format!("{out} sub {text}, end sub"),
        };
    }
    if let Some(sup) = sup {
        let text = speak(sup);
        let charge = is_species(base);
        if charge
            && let [MathNode::Number(size), MathNode::Symbol { text: sign, .. }] = sup.items()
            && let Some(sign) = [("+", "plus"), ("−", "minus")]
                .iter()
                .find_map(|(s, word)| (s == sign).then_some(word))
        {
            return format!("{out} {size} {sign} charge");
        }
        let suffix = match sup {
            _ if from_to => format!("to {text} of"),
            MathNode::Number(n) if n == "2" => "squared".into(),
            MathNode::Number(n) if n == "3" => "cubed".into(),
            MathNode::Symbol { text: "∘", .. } => "degrees".into(),
            MathNode::Symbol { text: "∗", .. } => "star".into(),
            MathNode::Symbol { text: "+", .. } if charge => "plus charge".into(),
            MathNode::Symbol { text: "−", .. } if charge => "minus charge".into(),
            MathNode::Symbol { text: "+", .. } => "superscript plus".into(),
            MathNode::Symbol { text: "−", .. } => "superscript minus".into(),
            MathNode::Symbol {
                text: "′" | "°", ..
            } => text,
            other if is_atom(other) => format!("to the power {text}"),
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
        "|" => "bar",
        "‖" => "double bar",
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
        "≡" | "≅" => "is congruent to",
        "∼" => "is similar to",
        "∝" => "is proportional to",
        "→" => "goes to",
        "⇌" => "is in equilibrium with",
        "⇒" => "implies",
        "⇔" => "if and only if",
        "∈" => "is in",
        "∉" => "is not in",
        "⊂" => "is a subset of",
        "⊆" => "is a subset of or equal to",
        "⊃" => "is a superset of",
        "⊇" => "is a superset of or equal to",
        "⊄" => "is not a subset of",
        "∋" => "contains",
        "∥" => "is parallel to",
        "⊥" => "is perpendicular to",
        "∣" => "vertical bar",
        "≪" => "is much less than",
        "≫" => "is much greater than",
        "≃" => "is similar or equal to",
        "≢" => "is not congruent to",
        "≮" => "is not less than",
        "≯" => "is not greater than",
        "←" => "comes from",
        "↔" => "goes both ways to",
        "⇐" => "is implied by",
        "↦" => "maps to",
        "↑" => "up arrow",
        "↓" => "down arrow",
        "¬" => "not",
        "∧" => "and",
        "∨" => "or",
        "∖" => "without",
        "⊕" => "circled plus",
        "⊗" => "circled times",
        "∘" => "composed with",
        "⋃" => "the union of",
        "⋂" => "the intersection of",
        "∵" => "because",
        "ℏ" => "h bar",
        "ℓ" => "script l",
        "✓" => "check mark",
        "□" => "box",
        "-" => "single bond",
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
        "…" | "⋯" | "⋮" | "⋱" => "and so on",
        ":" => "colon",
        "$" => "dollars",
        other => {
            let bracket = bracket_name(other);
            return if bracket.is_empty() { other } else { bracket }.to_owned();
        }
    }
    .to_owned()
}
