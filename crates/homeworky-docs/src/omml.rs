//! Native Word equations (Office Math Markup Language) from parsed formulas.

use std::fmt::Write as _;

use homeworky::math::{AccentKind, GridKind, MathNode, SymbolClass};

use crate::docx::xml_escape;

/// Namespace of the `m:` elements.
pub const MATH_NAMESPACE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";

/// Zero-width space for a slot that must exist but has nothing in it. An empty slot shows as a
/// dotted box in Word.
const EMPTY_SLOT: char = '\u{200b}';

/// Builds one `m:oMath` element that fits inside a `w:p`.
#[must_use]
pub fn inline_equation(math: &MathNode) -> String {
    let mut out = String::from("<m:oMath>");
    push_row(&mut out, math.items());
    out.push_str("</m:oMath>");
    out
}

/// Builds one centered `m:oMathPara` element that fits inside a `w:p`.
#[must_use]
pub fn display_equation(math: &MathNode) -> String {
    format!(
        "<m:oMathPara><m:oMathParaPr><m:jc m:val=\"center\"/></m:oMathParaPr>{}</m:oMathPara>",
        inline_equation(math)
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Face {
    /// Italic letters and plain digits.
    Math,
    /// Upright operators, functions.
    Upright,
    /// Bold upright letters.
    Bold,
    /// Ordinary words.
    Words,
}

fn push_run(out: &mut String, text: &str, face: Face) {
    if text.is_empty() {
        return;
    }
    let props = match face {
        Face::Math => "",
        Face::Upright => "<m:rPr><m:sty m:val=\"p\"/></m:rPr>",
        Face::Bold => "<m:rPr><m:sty m:val=\"b\"/></m:rPr>",
        Face::Words => "<m:rPr><m:nor/></m:rPr>",
    };
    let weight = if face == Face::Bold { "<w:b/>" } else { "" };
    let _ = write!(
        out,
        "<m:r>{props}<w:rPr><w:rFonts w:ascii=\"Cambria Math\" w:hAnsi=\"Cambria Math\"/>{weight}</w:rPr>\
<m:t xml:space=\"preserve\">{}</m:t></m:r>",
        xml_escape(text)
    );
}

fn push_row(out: &mut String, items: &[MathNode]) {
    let mut i = 0usize;
    while i < items.len() {
        match &items[i] {
            // Neighboring letters and digits share one run, so they are easy to edit.
            MathNode::Ident(_) | MathNode::Number(_) => {
                let mut text = String::new();
                while let Some(MathNode::Ident(t) | MathNode::Number(t)) = items.get(i) {
                    if text.ends_with(|c: char| c.is_ascii_digit())
                        && t.starts_with(|c: char| c.is_ascii_digit())
                    {
                        text.push(' ');
                    }
                    text.push_str(t);
                    i += 1;
                }
                push_run(out, &text, Face::Math);
                continue;
            }
            node if is_operator(node) => {
                let end = operand_end(items, i + 1, large_symbol(node).is_some());
                push_operator(out, node, &items[i + 1..end]);
                i = end;
                continue;
            }
            // A leading script belongs to the item after it, as in an isotope.
            MathNode::Script { base, sub, sup } if base.is_empty() && i + 1 < items.len() => {
                out.push_str("<m:sPre>");
                push_slot(out, "m:sub", sub.as_deref());
                push_slot(out, "m:sup", sup.as_deref());
                out.push_str("<m:e>");
                push_node(out, &items[i + 1]);
                out.push_str("</m:e></m:sPre>");
                i += 2;
                continue;
            }
            MathNode::Symbol {
                text,
                class: SymbolClass::Relation,
            } if items.len() > 1 => {
                // An aligned step such as `= 6` has one side only. LibreOffice marks the
                // missing side as an error unless something stands there.
                if i == 0 {
                    push_run(out, &EMPTY_SLOT.to_string(), Face::Words);
                }
                push_run(out, text, Face::Upright);
                if i + 1 == items.len() {
                    push_run(out, &EMPTY_SLOT.to_string(), Face::Words);
                }
            }
            // The sign of a charge, as in `Mg^{2+}`, is a mark and not an operator.
            MathNode::Symbol {
                text,
                class: SymbolClass::Binary,
            } if i > 0 && i + 1 == items.len() => {
                push_run(out, text, Face::Words);
                push_run(out, &EMPTY_SLOT.to_string(), Face::Words);
            }
            node => push_node(out, node),
        }
        i += 1;
    }
}

/// Large symbol such as `∑` at the base of the node.
fn large_symbol(node: &MathNode) -> Option<&'static str> {
    match node {
        MathNode::Symbol {
            text,
            class: SymbolClass::Large,
        } => Some(text),
        MathNode::Script { base, .. } if !matches!(**base, MathNode::Script { .. }) => {
            large_symbol(base)
        }
        _ => None,
    }
}

fn is_function(node: &MathNode) -> bool {
    match node {
        MathNode::Func(name) => name != "mod",
        MathNode::Script { base, .. } => matches!(**base, MathNode::Func(_)),
        _ => false,
    }
}

fn is_operator(node: &MathNode) -> bool {
    large_symbol(node).is_some() || is_function(node)
}

/// End of the items that an operator applies to. An integral runs to the next relation, and a
/// sum or function stops at the next plus or minus.
fn operand_end(items: &[MathNode], start: usize, large: bool) -> usize {
    let integral = large
        && items
            .get(start - 1)
            .and_then(large_symbol)
            .is_some_and(|s| matches!(s, "∫" | "∬" | "∮"));
    let mut end = start;
    while let Some(node) = items.get(end) {
        let stops = match node {
            MathNode::Symbol { class, .. } => match class {
                SymbolClass::Relation | SymbolClass::Punctuation | SymbolClass::Close => true,
                SymbolClass::Binary => !integral && end > start,
                _ => false,
            },
            MathNode::Over { .. } | MathNode::Space(true) => true,
            // `sin x cos x` is two functions.
            other => !large && end > start && is_function(other),
        };
        if stops {
            break;
        }
        end += 1;
    }
    end
}

fn push_operator(out: &mut String, node: &MathNode, operand: &[MathNode]) {
    let (sub, sup) = match node {
        MathNode::Script { sub, sup, .. } => (sub.as_deref(), sup.as_deref()),
        _ => (None, None),
    };
    if let Some(symbol) = large_symbol(node) {
        let limits = if matches!(symbol, "∫" | "∬" | "∮") {
            "subSup"
        } else {
            "undOvr"
        };
        let _ = write!(
            out,
            "<m:nary><m:naryPr><m:chr m:val=\"{symbol}\"/><m:limLoc m:val=\"{limits}\"/>"
        );
        if sub.is_none() {
            out.push_str("<m:subHide m:val=\"1\"/>");
        }
        if sup.is_none() {
            out.push_str("<m:supHide m:val=\"1\"/>");
        }
        out.push_str("</m:naryPr>");
        push_slot(out, "m:sub", sub);
        push_slot(out, "m:sup", sup);
        push_items(out, "m:e", operand);
        out.push_str("</m:nary>");
        return;
    }
    out.push_str("<m:func><m:fName>");
    match node {
        MathNode::Script { base, .. }
            if sup.is_none()
                && matches!(&**base, MathNode::Func(n)
                    if matches!(n.as_str(), "lim" | "max" | "min" | "sup" | "inf")) =>
        {
            out.push_str("<m:limLow>");
            push_slot(out, "m:e", Some(base));
            push_slot(out, "m:lim", sub);
            out.push_str("</m:limLow>");
        }
        _ => push_node(out, node),
    }
    out.push_str("</m:fName>");
    push_items(out, "m:e", operand);
    out.push_str("</m:func>");
}

fn push_items(out: &mut String, tag: &str, items: &[MathNode]) {
    let _ = write!(out, "<{tag}>");
    let before = out.len();
    push_row(out, items);
    if out.len() == before {
        push_run(out, &EMPTY_SLOT.to_string(), Face::Math);
    }
    let _ = write!(out, "</{tag}>");
}

fn push_slot(out: &mut String, tag: &str, node: Option<&MathNode>) {
    push_items(out, tag, node.map_or(&[], MathNode::items));
}

fn push_node(out: &mut String, node: &MathNode) {
    match node {
        MathNode::Row(items) => push_row(out, items),
        MathNode::Number(t) | MathNode::Ident(t) => push_run(out, t, Face::Math),
        MathNode::Bold(t) => push_run(out, t, Face::Bold),
        // A chemical bond, which Word would otherwise space like a minus sign.
        MathNode::Symbol { text: "-", .. } => push_run(out, "-", Face::Words),
        MathNode::Symbol { text, .. } => push_run(out, text, Face::Upright),
        MathNode::Other(c) => push_run(out, &c.to_string(), Face::Upright),
        MathNode::Func(t) => push_run(out, t, Face::Upright),
        MathNode::Text(t) => push_run(out, t, Face::Words),
        MathNode::Space(wide) => {
            push_run(out, if *wide { "\u{2003}" } else { "\u{2009}" }, Face::Math);
        }
        MathNode::Fraction(num, den) => {
            out.push_str("<m:f>");
            push_slot(out, "m:num", Some(num));
            push_slot(out, "m:den", Some(den));
            out.push_str("</m:f>");
        }
        MathNode::Binomial(n, k) => {
            push_delimiters(out, "(", ")");
            out.push_str("<m:e><m:f><m:fPr><m:type m:val=\"noBar\"/></m:fPr>");
            push_slot(out, "m:num", Some(n));
            push_slot(out, "m:den", Some(k));
            out.push_str("</m:f></m:e></m:d>");
        }
        MathNode::Root { index, body } => {
            if let Some(index) = index {
                out.push_str("<m:rad>");
                push_slot(out, "m:deg", Some(index));
            } else {
                out.push_str("<m:rad><m:radPr><m:degHide m:val=\"1\"/></m:radPr><m:deg/>");
            }
            push_slot(out, "m:e", Some(body));
            out.push_str("</m:rad>");
        }
        MathNode::Script { base, sub, sup } => {
            let tag = match (sub, sup) {
                (Some(_), Some(_)) => "m:sSubSup",
                (Some(_), None) => "m:sSub",
                _ => "m:sSup",
            };
            let _ = write!(out, "<{tag}>");
            push_slot(out, "m:e", Some(base));
            if let Some(sub) = sub {
                push_slot(out, "m:sub", Some(sub));
            }
            if let Some(sup) = sup {
                push_slot(out, "m:sup", Some(sup));
            }
            let _ = write!(out, "</{tag}>");
        }
        MathNode::Fenced { open, close, body } => {
            push_delimiters(out, open, close);
            push_slot(out, "m:e", Some(body));
            out.push_str("</m:d>");
        }
        MathNode::Accent(kind, body) => push_accent(out, *kind, body),
        MathNode::Over { base, over } => {
            out.push_str("<m:limUpp>");
            push_slot(out, "m:e", Some(base));
            push_slot(out, "m:lim", Some(over));
            out.push_str("</m:limUpp>");
        }
        MathNode::Grid(kind, rows) => push_grid(out, *kind, rows),
    }
}

/// Opens an `m:d` element. The caller adds `m:e` and the end tag.
fn push_delimiters(out: &mut String, open: &str, close: &str) {
    let _ = write!(
        out,
        "<m:d><m:dPr><m:begChr m:val=\"{}\"/><m:endChr m:val=\"{}\"/></m:dPr>",
        xml_escape(open),
        xml_escape(close)
    );
}

fn push_accent(out: &mut String, kind: AccentKind, body: &MathNode) {
    let (start, end) = match kind {
        AccentKind::Bar => (
            "<m:bar><m:barPr><m:pos m:val=\"top\"/></m:barPr>",
            "</m:bar>",
        ),
        AccentKind::Underline => (
            "<m:bar><m:barPr><m:pos m:val=\"bot\"/></m:barPr>",
            "</m:bar>",
        ),
        AccentKind::Boxed => ("<m:borderBox>", "</m:borderBox>"),
        AccentKind::Cancel => (
            "<m:borderBox><m:borderBoxPr><m:hideTop m:val=\"1\"/><m:hideBot m:val=\"1\"/>\
<m:hideLeft m:val=\"1\"/><m:hideRight m:val=\"1\"/><m:strikeBLTR m:val=\"1\"/></m:borderBoxPr>",
            "</m:borderBox>",
        ),
        AccentKind::Vector => (
            "<m:acc><m:accPr><m:chr m:val=\"\u{20d7}\"/></m:accPr>",
            "</m:acc>",
        ),
        AccentKind::Hat => (
            "<m:acc><m:accPr><m:chr m:val=\"\u{0302}\"/></m:accPr>",
            "</m:acc>",
        ),
        AccentKind::Tilde => (
            "<m:acc><m:accPr><m:chr m:val=\"\u{0303}\"/></m:accPr>",
            "</m:acc>",
        ),
        AccentKind::Dot => (
            "<m:acc><m:accPr><m:chr m:val=\"\u{0307}\"/></m:accPr>",
            "</m:acc>",
        ),
        AccentKind::DoubleDot => (
            "<m:acc><m:accPr><m:chr m:val=\"\u{0308}\"/></m:accPr>",
            "</m:acc>",
        ),
    };
    out.push_str(start);
    push_slot(out, "m:e", Some(body));
    out.push_str(end);
}

fn push_grid(out: &mut String, kind: GridKind, rows: &[Vec<MathNode>]) {
    let (open, close) = match kind {
        GridKind::Matrix { open, close } => (open, close),
        GridKind::Cases => ("{", ""),
        GridKind::Aligned => ("", ""),
    };
    let fenced = !open.is_empty();
    if fenced {
        push_delimiters(out, open, close);
        out.push_str("<m:e>");
    }
    let columns = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
    out.push_str("<m:m><m:mPr>");
    if kind == GridKind::Aligned {
        // No gap, so `=` sits where the writer lined it up.
        out.push_str("<m:cGpRule m:val=\"3\"/><m:cGp m:val=\"0\"/>");
    }
    out.push_str("<m:mcs>");
    for column in 0..columns {
        let side = match kind {
            GridKind::Matrix { .. } => "center",
            GridKind::Aligned if columns == 1 => "center",
            GridKind::Aligned if column % 2 == 0 => "right",
            GridKind::Cases | GridKind::Aligned => "left",
        };
        let _ = write!(
            out,
            "<m:mc><m:mcPr><m:count m:val=\"1\"/><m:mcJc m:val=\"{side}\"/></m:mcPr></m:mc>"
        );
    }
    out.push_str("</m:mcs></m:mPr>");
    for row in rows {
        out.push_str("<m:mr>");
        for column in 0..columns {
            push_slot(out, "m:e", row.get(column));
        }
        out.push_str("</m:mr>");
    }
    out.push_str("</m:m>");
    if fenced {
        out.push_str("</m:e></m:d>");
    }
}
