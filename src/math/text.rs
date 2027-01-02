//! Readable Unicode rendering of a parsed formula.
//!
//! The rule is that a reader must recover the same expression: fractions and roots get
//! parentheses whenever leaving them out could change the meaning, and scripts only become
//! small characters when every character has one.

use super::{AccentKind, GridKind, MathNode, SymbolClass};

/// How a node behaves next to its neighbors.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    Operand,
    Func,
    Large,
    Binary,
    Slash,
    Relation,
    Punctuation,
    Open,
    Close,
    Ordinary,
    Postfix,
    Space,
    Empty,
}

pub(super) fn role(node: &MathNode) -> Role {
    match node {
        MathNode::Space(_) => Role::Space,
        MathNode::Func(_) => Role::Func,
        MathNode::Symbol { class, .. } => match class {
            SymbolClass::Ordinary => Role::Ordinary,
            SymbolClass::Binary => Role::Binary,
            SymbolClass::Slash => Role::Slash,
            SymbolClass::Relation => Role::Relation,
            SymbolClass::Punctuation => Role::Punctuation,
            SymbolClass::Open => Role::Open,
            SymbolClass::Close => Role::Close,
            SymbolClass::Large => Role::Large,
            SymbolClass::Postfix => Role::Postfix,
        },
        MathNode::Script { base, .. } | MathNode::Over { base, .. } => match role(base) {
            Role::Empty => Role::Operand,
            other => other,
        },
        MathNode::Row(items) if items.is_empty() => Role::Empty,
        _ => Role::Operand,
    }
}

impl Role {
    /// Whether something with this role can be multiplied by what follows it.
    pub(super) fn ends_operand(self) -> bool {
        matches!(
            self,
            Self::Operand | Self::Close | Self::Postfix | Self::Ordinary
        )
    }

    fn starts_operand(self) -> bool {
        matches!(
            self,
            Self::Operand | Self::Open | Self::Func | Self::Large | Self::Postfix | Self::Ordinary
        )
    }
}

/// Nearest visible neighbor role before and after position `at`.
pub(super) fn neighbors(items: &[MathNode], at: usize) -> (Role, Role) {
    let visible = |n: &MathNode| !matches!(role(n), Role::Space | Role::Empty);
    let before = items[..at].iter().rev().find(|n| visible(n));
    let after = items[at + 1..].iter().find(|n| visible(n));
    (
        before.map_or(Role::Empty, role),
        after.map_or(Role::Empty, role),
    )
}

impl MathNode {
    /// Renders the formula on one line of readable Unicode text.
    ///
    /// Rows of aligned steps are separated by semicolons. Use
    /// [`MathNode::to_unicode_lines`] to keep them on separate lines.
    #[must_use]
    pub fn to_unicode(&self) -> String {
        self.to_unicode_lines().join("; ")
    }

    /// Renders the formula with one entry for each row of aligned steps.
    #[must_use]
    pub fn to_unicode_lines(&self) -> Vec<String> {
        if let Self::Grid(GridKind::Aligned, rows) = self {
            return rows
                .iter()
                .map(|cells| row_text(&joined_cells(cells), false).trim().to_owned())
                .filter(|line| !line.is_empty())
                .collect();
        }
        vec![row_text(self.items(), false).trim().to_owned()]
    }
}

/// Cells of one aligned row as a single run of items.
pub(super) fn joined_cells(cells: &[MathNode]) -> Vec<MathNode> {
    cells.iter().flat_map(|c| c.items().to_vec()).collect()
}

fn push_space(out: &mut String) {
    if !out.is_empty() && !out.ends_with(char::is_whitespace) {
        out.push(' ');
    }
}

fn row_text(items: &[MathNode], tight: bool) -> String {
    let mut out = String::new();
    for (i, node) in items.iter().enumerate() {
        let (prev, next) = neighbors(items, i);
        let this = role(node);
        match this {
            Role::Empty => continue,
            Role::Space => {
                if !out.ends_with(char::is_whitespace) {
                    out.push(' ');
                }
                if matches!(node, MathNode::Space(true)) && !out.is_empty() {
                    out.push_str("  ");
                }
                continue;
            }
            Role::Binary if prev.ends_operand() => {
                spaced(&mut out, &node_text(node, next), tight);
                continue;
            }
            Role::Relation => {
                spaced(&mut out, &node_text(node, next), tight);
                continue;
            }
            Role::Func | Role::Large if prev.ends_operand() => push_space(&mut out),
            _ if matches!(prev, Role::Func | Role::Large)
                && !matches!(
                    this,
                    Role::Open | Role::Close | Role::Punctuation | Role::Slash
                )
                && !starts_with_bracket(node) =>
            {
                push_space(&mut out);
            }
            _ => {}
        }
        if let MathNode::Fraction(num, den) = node {
            let mixed = prev == Role::Operand
                && matches!(previous_visible(items, i), Some(MathNode::Number(_)))
                && matches!(**num, MathNode::Number(_))
                && matches!(**den, MathNode::Number(_));
            let fraction = fraction_text(num, den);
            if mixed {
                push_space(&mut out);
            }
            let crowded = (prev.ends_operand() && !mixed)
                || matches!(prev, Role::Func | Role::Slash)
                || follows_division(items, i)
                || next.starts_operand()
                || next == Role::Slash;
            if crowded {
                // `sin(x/2)` needs no gap once the parentheses are there.
                if prev == Role::Func && out.ends_with(' ') && !out.ends_with(") ") {
                    out.pop();
                }
                out.push('(');
                out.push_str(&fraction);
                out.push(')');
            } else {
                out.push_str(&fraction);
            }
            continue;
        }
        // Two numbers side by side must not run together into one.
        if matches!(node, MathNode::Number(_)) && out.ends_with(|c: char| c.is_ascii_digit()) {
            out.push(' ');
        }
        let text = node_text(node, next);
        if text.starts_with(is_raised) && out.ends_with(|c: char| c.is_alphanumeric() || c == ')') {
            // `2⁵√(x)` would read as a power of 2, and `2¹⁴C` as well.
            if matches!(node, MathNode::Script { base, .. } if base.is_empty()) {
                if out.ends_with(|c: char| c.is_ascii_digit()) {
                    out.push(' ');
                }
            } else {
                out.push('(');
                out.push_str(&text);
                out.push(')');
                continue;
            }
        }
        out.push_str(&text);
        if this == Role::Punctuation && !tight && next != Role::Empty {
            out.push(' ');
        }
    }
    out
}

fn previous_visible(items: &[MathNode], at: usize) -> Option<&MathNode> {
    items[..at]
        .iter()
        .rev()
        .find(|n| !matches!(role(n), Role::Space | Role::Empty))
}

fn follows_division(items: &[MathNode], at: usize) -> bool {
    matches!(
        previous_visible(items, at),
        Some(MathNode::Symbol { text: "÷", .. })
    )
}

fn starts_with_bracket(node: &MathNode) -> bool {
    match node {
        MathNode::Fenced { open, .. } => !open.is_empty(),
        MathNode::Script { base, .. } => starts_with_bracket(base),
        _ => false,
    }
}

fn spaced(out: &mut String, text: &str, tight: bool) {
    if tight {
        out.push_str(text);
    } else {
        push_space(out);
        out.push_str(text);
        out.push(' ');
    }
}

fn fraction_text(num: &MathNode, den: &MathNode) -> String {
    let differential = is_differential(num) && is_differential(den);
    let side = |node: &MathNode| {
        if differential {
            row_text(node.items(), false)
        } else {
            grouped(node)
        }
    };
    format!("{}/{}", side(num), side(den))
}

/// `d` or `dx`, so that a derivative reads `dy/dx`.
fn is_differential(node: &MathNode) -> bool {
    match node.items() {
        [MathNode::Ident(d)] | [MathNode::Ident(d), MathNode::Ident(_)] => d == "d",
        _ => false,
    }
}

/// Text of a node, in parentheses unless it is a single unit.
fn grouped(node: &MathNode) -> String {
    let text = row_text(node.items(), false);
    if is_unit(node) {
        text
    } else {
        format!("({text})")
    }
}

fn is_unit(node: &MathNode) -> bool {
    match node {
        MathNode::Accent(AccentKind::Boxed | AccentKind::Cancel, body) => is_unit(body),
        MathNode::Number(_)
        | MathNode::Ident(_)
        | MathNode::Bold(_)
        | MathNode::Root { .. }
        | MathNode::Binomial(..)
        | MathNode::Accent(..) => true,
        MathNode::Symbol { class, .. } => *class == SymbolClass::Ordinary,
        MathNode::Text(t) => !t.trim().contains([' ', '/', '+', '-']),
        MathNode::Fenced { open, close, .. } => !open.is_empty() && !close.is_empty(),
        MathNode::Script { base, .. } => !base.is_empty() && is_unit(base),
        MathNode::Row(items) => matches!(items.as_slice(), [only] if is_unit(only)),
        _ => false,
    }
}

fn node_text(node: &MathNode, next: Role) -> String {
    match node {
        MathNode::Row(items) => row_text(items, false),
        MathNode::Number(t) | MathNode::Ident(t) | MathNode::Func(t) | MathNode::Text(t) => {
            t.clone()
        }
        MathNode::Bold(t) => t.chars().map(bold_letter).collect(),
        MathNode::Symbol { text, .. } => (*text).to_owned(),
        MathNode::Other(c) => c.to_string(),
        MathNode::Space(_) => " ".into(),
        MathNode::Fraction(num, den) => fraction_text(num, den),
        MathNode::Binomial(n, k) => format!(
            "({} choose {})",
            row_text(n.items(), false),
            row_text(k.items(), false)
        ),
        MathNode::Root { index, body } => root_text(index.as_deref(), body),
        MathNode::Script { base, sub, sup } => {
            script_text(base, sub.as_deref(), sup.as_deref(), next)
        }
        MathNode::Fenced { open, close, body } => {
            format!("{open}{}{close}", row_text(body.items(), false).trim())
        }
        MathNode::Accent(kind, body) => accent_text(*kind, body),
        MathNode::Over { base, over } => format!(
            "{}[{}]",
            node_text(base, Role::Empty),
            row_text(over.items(), false).trim()
        ),
        MathNode::Grid(kind, rows) => grid_text(*kind, rows),
    }
}

fn root_text(index: Option<&MathNode>, body: &MathNode) -> String {
    let inner = row_text(body.items(), false);
    let inner = inner.trim();
    match index {
        None => format!("√({inner})"),
        Some(MathNode::Number(n)) if n == "2" => format!("√({inner})"),
        Some(MathNode::Number(n)) if n == "3" => format!("∛({inner})"),
        Some(MathNode::Number(n)) if n == "4" => format!("∜({inner})"),
        Some(other) => small(other, superscript).map_or_else(
            || format!("root[{}]({inner})", row_text(other.items(), false)),
            |i| format!("{i}√({inner})"),
        ),
    }
}

fn script_text(
    base: &MathNode,
    sub: Option<&MathNode>,
    sup: Option<&MathNode>,
    next: Role,
) -> String {
    let base_text = row_text(base.items(), false);
    let needs_group = matches!(
        base,
        MathNode::Fraction(..) | MathNode::Root { .. } | MathNode::Script { .. }
    );
    let mut out = if needs_group {
        format!("({base_text})")
    } else {
        base_text
    };
    if let Some(sub) = sub {
        out.push_str(&small(sub, subscript).unwrap_or_else(|| {
            let alone = sup.is_none() && !next.starts_operand();
            format!("_{}", script_group(sub, alone))
        }));
    }
    if let Some(sup) = sup {
        let degree = matches!(sup, MathNode::Symbol { text: "∘", .. });
        let mark = match sup {
            MathNode::Symbol {
                text: text @ ("′" | "°"),
                ..
            } => Some((*text).to_owned()),
            _ if degree => Some("°".to_owned()),
            _ => small(sup, superscript),
        };
        out.push_str(
            &mark.unwrap_or_else(|| format!("^{}", script_group(sup, !next.starts_operand()))),
        );
    }
    out
}

/// Script that has no small characters. `alone` means nothing follows that could be read as
/// part of the script.
fn script_group(node: &MathNode, alone: bool) -> String {
    let text = row_text(node.items(), true);
    let bracketed = matches!(node, MathNode::Fenced { open: "(", .. });
    let single = matches!(
        node,
        MathNode::Number(_) | MathNode::Ident(_) | MathNode::Bold(_) | MathNode::Symbol { .. }
    ) || matches!(node, MathNode::Text(t) if t.chars().all(char::is_alphanumeric));
    if bracketed || (alone && single) {
        text
    } else {
        format!("({})", text.trim())
    }
}

/// Every character in its small form, or `None` when one has none.
fn small(node: &MathNode, map: fn(char) -> Option<char>) -> Option<String> {
    let simple = node.items().iter().all(|n| {
        matches!(
            n,
            MathNode::Number(_) | MathNode::Ident(_) | MathNode::Symbol { .. }
        )
    });
    if !simple || node.is_empty() {
        return None;
    }
    row_text(node.items(), true).chars().map(map).collect()
}

/// Plain text of a script that has no inner structure, such as `2-` or `max`.
pub(super) fn flat_script(node: &MathNode) -> Option<String> {
    let flat = !node.is_empty()
        && node.items().iter().all(|n| match n {
            MathNode::Number(_) | MathNode::Ident(_) | MathNode::Symbol { .. } => true,
            MathNode::Text(t) => t.chars().all(char::is_alphanumeric),
            _ => false,
        });
    flat.then(|| row_text(node.items(), true))
}

fn superscript(c: char) -> Option<char> {
    Some(match c {
        '0' => '⁰',
        '1' => '¹',
        '2' => '²',
        '3' => '³',
        '4'..='9' => char::from_u32(0x2070 + (c as u32 - '0' as u32))?,
        '+' => '⁺',
        '−' => '⁻',
        '=' => '⁼',
        'n' => 'ⁿ',
        'i' => 'ⁱ',
        'x' => 'ˣ',
        _ => return None,
    })
}

fn is_raised(c: char) -> bool {
    matches!(
        c,
        '⁰' | '¹' | '²' | '³' | '⁴'..='⁹' | '⁺' | '⁻' | '⁼' | 'ⁿ' | 'ⁱ' | 'ˣ'
    )
}

fn subscript(c: char) -> Option<char> {
    Some(match c {
        '0'..='9' => char::from_u32(0x2080 + (c as u32 - '0' as u32))?,
        '+' => '₊',
        '−' => '₋',
        '=' => '₌',
        'a' => 'ₐ',
        'e' => 'ₑ',
        'i' => 'ᵢ',
        'j' => 'ⱼ',
        'k' => 'ₖ',
        'm' => 'ₘ',
        'n' => 'ₙ',
        'p' => 'ₚ',
        's' => 'ₛ',
        't' => 'ₜ',
        'x' => 'ₓ',
        _ => return None,
    })
}

fn bold_letter(c: char) -> char {
    let code = match c {
        'A'..='Z' => 0x1_D400 + (c as u32 - 'A' as u32),
        'a'..='z' => 0x1_D41A + (c as u32 - 'a' as u32),
        _ => return c,
    };
    char::from_u32(code).unwrap_or(c)
}

fn accent_text(kind: AccentKind, body: &MathNode) -> String {
    let text = row_text(body.items(), false);
    let text = text.trim();
    let (mark, word) = match kind {
        // The value is the same with or without the box or strike.
        AccentKind::Boxed | AccentKind::Cancel => return text.to_owned(),
        AccentKind::Bar => ('\u{0305}', "bar"),
        AccentKind::Underline => ('\u{0332}', "underline"),
        AccentKind::Vector => ('\u{20d7}', "vec"),
        AccentKind::Hat => ('\u{0302}', "hat"),
        AccentKind::Tilde => ('\u{0303}', "tilde"),
        AccentKind::Dot => ('\u{0307}', "dot"),
        AccentKind::DoubleDot => ('\u{0308}', "ddot"),
    };
    let stretches = matches!(kind, AccentKind::Bar | AccentKind::Underline);
    let plain = text.chars().all(char::is_alphanumeric);
    if plain && (stretches || text.chars().count() == 1) {
        text.chars().flat_map(|c| [c, mark]).collect()
    } else {
        format!("{word}({text})")
    }
}

fn grid_text(kind: GridKind, rows: &[Vec<MathNode>]) -> String {
    let cell = |c: &MathNode| {
        row_text(c.items(), false)
            .trim()
            .trim_end_matches(',')
            .to_owned()
    };
    match kind {
        GridKind::Aligned => rows
            .iter()
            .map(|cells| row_text(&joined_cells(cells), false).trim().to_owned())
            .filter(|r| !r.is_empty())
            .collect::<Vec<_>>()
            .join("; "),
        GridKind::Cases => {
            let body = rows
                .iter()
                .map(|cells| {
                    cells
                        .iter()
                        .map(cell)
                        .filter(|c| !c.is_empty())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .collect::<Vec<_>>()
                .join("; ");
            format!("{{{body}}}")
        }
        GridKind::Matrix { open, close } => {
            let body = rows
                .iter()
                .map(|cells| cells.iter().map(cell).collect::<Vec<_>>().join(", "))
                .collect::<Vec<_>>()
                .join("; ");
            match open {
                "" => format!("[{body}]"),
                "|" => format!("det[{body}]"),
                _ => format!("{open}{body}{close}"),
            }
        }
    }
}
