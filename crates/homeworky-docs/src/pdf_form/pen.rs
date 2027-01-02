//! Draws short answers with the standard PDF fonts.
//!
//! Every PDF viewer supplies Helvetica and Symbol, so no font file is embedded. That covers
//! Western and Central European letters, Greek and common math signs. Anything else (Japanese,
//! Arabic, emoji) cannot be drawn this way, and callers must report it instead of dropping it.
//!
//! Browsers leave out ready-made glyphs such as `zacute`, which are not in the original
//! Helvetica set. Those letters are therefore drawn as a base letter with its accent on top.

use std::fmt::Write as _;

use lopdf::{Dictionary, Document, ObjectId, dictionary};

use super::tables::{COMPOSED, HELVETICA, SYMBOLS, WIN_ANSI_HIGH};

/// Characters at `WinAnsiEncoding` codes 0x80 to 0x9F.
const WIN_ANSI_C1: [(char, u8); 27] = [
    ('\u{20AC}', 0x80),
    ('\u{201A}', 0x82),
    ('\u{0192}', 0x83),
    ('\u{201E}', 0x84),
    ('\u{2026}', 0x85),
    ('\u{2020}', 0x86),
    ('\u{2021}', 0x87),
    ('\u{02C6}', 0x88),
    ('\u{2030}', 0x89),
    ('\u{0160}', 0x8A),
    ('\u{2039}', 0x8B),
    ('\u{0152}', 0x8C),
    ('\u{017D}', 0x8E),
    ('\u{2018}', 0x91),
    ('\u{2019}', 0x92),
    ('\u{201C}', 0x93),
    ('\u{201D}', 0x94),
    ('\u{2022}', 0x95),
    ('\u{2013}', 0x96),
    ('\u{2014}', 0x97),
    ('\u{02DC}', 0x98),
    ('\u{2122}', 0x99),
    ('\u{0161}', 0x9A),
    ('\u{203A}', 0x9B),
    ('\u{0153}', 0x9C),
    ('\u{017E}', 0x9E),
    ('\u{0178}', 0x9F),
];

const SUPERSCRIPTS: [(char, char); 14] = [
    ('\u{2070}', '0'),
    ('\u{00B9}', '1'),
    ('\u{00B2}', '2'),
    ('\u{00B3}', '3'),
    ('\u{2074}', '4'),
    ('\u{2075}', '5'),
    ('\u{2076}', '6'),
    ('\u{2077}', '7'),
    ('\u{2078}', '8'),
    ('\u{2079}', '9'),
    ('\u{207A}', '+'),
    ('\u{207B}', '-'),
    ('\u{207F}', 'n'),
    ('\u{02E3}', 'x'),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Face {
    Text,
    Standard,
    Symbol,
}

impl Face {
    const fn resource_name(self) -> &'static str {
        match self {
            Self::Text => "HwText",
            Self::Standard => "HwStandard",
            Self::Symbol => "HwSymbol",
        }
    }
}

/// A character as one or two glyphs of a face.
#[derive(Clone, Copy)]
struct Glyph {
    face: Face,
    code: u8,
    accent: u8,
    width: u16,
}

fn glyph(ch: char) -> Option<Glyph> {
    let simple = |face, code, width| {
        Some(Glyph {
            face,
            code,
            accent: 0,
            width,
        })
    };
    let code = u32::from(ch);
    if (32..127).contains(&code) {
        let byte = u8::try_from(code).ok()?;
        return simple(Face::Text, byte, HELVETICA[usize::from(byte - 32)]);
    }
    let ansi = if (0xA0..=0xFF).contains(&code) {
        u8::try_from(code).ok()
    } else {
        WIN_ANSI_C1.iter().find(|(c, _)| *c == ch).map(|(_, b)| *b)
    };
    if let Some(byte) = ansi {
        return simple(Face::Text, byte, WIN_ANSI_HIGH[usize::from(byte - 128)]);
    }
    if let Some((_, code, accent, width)) = COMPOSED.iter().find(|(c, ..)| *c == ch) {
        return Some(Glyph {
            face: Face::Standard,
            code: *code,
            accent: *accent,
            width: *width,
        });
    }
    let (_, code, width) = SYMBOLS.iter().find(|(c, ..)| *c == ch)?;
    simple(Face::Symbol, *code, *width)
}

/// Rewrites spacing, hyphen and exponent variants into characters the pen can draw without
/// changing what the answer says. Exponents beyond the built-in ones become `^4`.
pub(super) fn normalize(text: &str) -> String {
    let is_sup = |c: char| SUPERSCRIPTS.iter().find(|(s, _)| *s == c).map(|(_, d)| *d);
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.replace("\r\n", "\n").chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if is_sup(ch).is_some() {
            let run: Vec<char> = chars[i..]
                .iter()
                .copied()
                .take_while(|c| is_sup(*c).is_some())
                .collect();
            i += run.len();
            if run.iter().all(|c| glyph(*c).is_some()) {
                out.extend(run);
            } else {
                let raised: String = run.into_iter().filter_map(is_sup).collect();
                // x with a raised 4 and then a 5 is not x^45.
                if chars.get(i).is_some_and(|c| c.is_alphanumeric()) {
                    let _ = write!(out, "^({raised})");
                } else {
                    let _ = write!(out, "^{raised}");
                }
            }
            continue;
        }
        match ch {
            '\r' | '\n' => out.push('\n'),
            '\u{2080}'..='\u{2089}' => {
                let run: String = chars[i..].iter().copied().map_while(lowered).collect();
                i += run.chars().count();
                if in_formula(&chars, i - 1) {
                    out.push_str(&run);
                } else {
                    // The lowered 2 in log of 8 to base 2 must not become part of a number.
                    let _ = write!(out, "_{run}");
                    if chars.get(i).is_some_and(|c| c.is_alphanumeric()) {
                        out.push(' ');
                    }
                }
                continue;
            }
            '\t' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' => out.push(' '),
            '\u{200B}'..='\u{200F}' | '\u{2060}' | '\u{FE0E}' | '\u{FE0F}' | '\u{FEFF}' => {}
            '\u{2010}' | '\u{2011}' => out.push('-'),
            '\u{2126}' => out.push('\u{03A9}'),
            '\u{2206}' => out.push('\u{0394}'),
            c if c.is_control() => {}
            c => out.push(c),
        }
        i += 1;
    }
    out
}

fn lowered(ch: char) -> Option<char> {
    let digit = u32::from(ch).checked_sub(0x2080).filter(|d| *d < 10)?;
    char::from_digit(digit, 10)
}

/// Whether the lowered digit at `at` is part of a chemical formula such as `H2SO4`, where a
/// digit on the line means the same.
fn in_formula(chars: &[char], at: usize) -> bool {
    const ELEMENTS: [&str; 46] = [
        "H", "He", "Li", "Be", "B", "C", "N", "O", "F", "Ne", "Na", "Mg", "Al", "Si", "P", "S",
        "Cl", "Ar", "K", "Ca", "Ti", "Cr", "Mn", "Fe", "Co", "Ni", "Cu", "Zn", "As", "Se", "Br",
        "Kr", "Rb", "Sr", "Ag", "Cd", "Sn", "Sb", "I", "Xe", "Cs", "Ba", "Pt", "Au", "Hg", "Pb",
    ];
    const ALONE: [&str; 9] = ["H2", "N2", "O2", "O3", "F2", "Cl2", "Br2", "I2", "S8"];
    let part = |c: &char| c.is_ascii_alphabetic() || lowered(*c).is_some() || "()[]".contains(*c);
    let from = chars[..at]
        .iter()
        .rposition(|c| !part(c))
        .map_or(0, |p| p + 1);
    let to = chars[at..]
        .iter()
        .position(|c| !part(c))
        .map_or(chars.len(), |p| at + p);
    let word = &chars[from..to];
    let plain: String = word.iter().map(|c| lowered(*c).unwrap_or(*c)).collect();
    if ALONE.contains(&plain.as_str()) {
        return true;
    }
    let mut elements = 0;
    let mut i = 0;
    while i < word.len() {
        if word[i].is_ascii_uppercase() {
            let two: String = word[i..].iter().take(2).collect();
            let len = if two.len() == 2 && ELEMENTS.contains(&two.as_str()) {
                2
            } else {
                1
            };
            if len == 1 && !ELEMENTS.contains(&word[i].to_string().as_str()) {
                return false;
            }
            elements += 1;
            i += len;
        } else if word[i].is_ascii_lowercase() {
            return false;
        } else {
            i += 1;
        }
    }
    elements >= 2
}

/// Distinct characters of `text` that the pen cannot draw.
pub(super) fn undrawable(text: &str) -> Vec<char> {
    let mut missing = Vec::new();
    for ch in text.chars() {
        if ch != '\n' && glyph(ch).is_none() && !missing.contains(&ch) {
            missing.push(ch);
        }
    }
    missing
}

/// Width of `text` in points at `size`.
pub(super) fn width(text: &str, size: f64) -> f64 {
    let units: u32 = text
        .chars()
        .filter_map(glyph)
        .map(|g| u32::from(g.width))
        .sum();
    f64::from(units) * size / 1000.0
}

/// Writes the operators that show `text` from the current text position.
pub(super) fn show(out: &mut String, text: &str, size: f64) {
    let mut face: Option<Face> = None;
    let mut open = false;
    for ch in text.chars() {
        let Some(glyph) = glyph(ch) else { continue };
        if open && (face != Some(glyph.face) || glyph.accent != 0) {
            out.push_str("> Tj ");
            open = false;
        }
        if face != Some(glyph.face) {
            let _ = write!(out, "/{} {size:.2} Tf ", glyph.face.resource_name());
            face = Some(glyph.face);
        }
        if glyph.accent == 0 {
            if !open {
                out.push('<');
                open = true;
            }
            let _ = write!(out, "{:02X}", glyph.code);
        } else {
            show_composed(out, ch, glyph, size);
        }
    }
    if open {
        out.push_str("> Tj");
    }
    out.push('\n');
}

/// Shows a base letter, steps back, and adds its accent. Copied text still gives the real letter.
fn show_composed(out: &mut String, ch: char, glyph: Glyph, size: f64) {
    const ACCENT_WIDTH: i32 = 333;
    let base = match glyph.code {
        // The letter without its dot is as wide as the one with it.
        0xF5 => HELVETICA[usize::from(b'i' - 32)],
        code => HELVETICA[usize::from(code - 32)],
    };
    let (base, width) = (i32::from(base), i32::from(glyph.width));
    let tall = glyph.code.is_ascii_uppercase() || glyph.code == b'l';
    // Where the accent starts, how wide it is and how far it is raised, in thousandths.
    let (start, wide, raise) = match glyph.accent {
        0x2C => ((base - 278) / 2, 278, -230),
        0x27 => (base - 40, 222, 0),
        0x60 => ((base - 222) / 2, 222, 60),
        0xCE => (base - ACCENT_WIDTH + 20, ACCENT_WIDTH, 0),
        0xCB => ((base - ACCENT_WIDTH) / 2, ACCENT_WIDTH, 0),
        // The bar of a struck-through d.
        0xC5 if glyph.code == b'd' => (base - ACCENT_WIDTH + 50, ACCENT_WIDTH, 0),
        0xC5 if glyph.code == b'D' => (-60, ACCENT_WIDTH, -260),
        _ => (
            (base - ACCENT_WIDTH) / 2,
            ACCENT_WIDTH,
            if tall { 200 } else { 0 },
        ),
    };
    let mut units = [0; 2];
    let _ = write!(out, "/Span <</ActualText <FEFF");
    for unit in ch.encode_utf16(&mut units) {
        let _ = write!(out, "{unit:04X}");
    }
    let _ = write!(
        out,
        ">>> BDC [<{:02X}> {}] TJ {:.2} Ts [<{:02X}> {}] TJ 0 Ts EMC ",
        glyph.code,
        base - start,
        f64::from(raise) * size / 1000.0,
        glyph.accent,
        start + wide - width,
    );
}

/// Writes one line of `text` with its baseline starting at `x`, `y`.
pub(super) fn show_at(out: &mut String, text: &str, size: f64, x: f64, y: f64) {
    let _ = write!(out, "BT 1 0 0 1 {x:.2} {y:.2} Tm ");
    show(out, text, size);
    out.push_str("ET\n");
}

/// Breaks `text` into lines. Line `i` may be as wide as `widths[i]`; the last width repeats.
/// A word wider than its line is split between letters.
pub(super) fn wrap(text: &str, size: f64, widths: &[f64]) -> Vec<String> {
    let limit = |index: usize| {
        widths
            .get(index)
            .or_else(|| widths.last())
            .copied()
            .unwrap_or(0.0)
    };
    let mut lines: Vec<String> = Vec::new();
    for paragraph in text.split('\n') {
        // A line that fits keeps its own spacing, which matters for code and columns.
        if width(paragraph, size) <= limit(lines.len()) {
            lines.push(paragraph.to_owned());
            continue;
        }
        let mut line = String::new();
        for word in paragraph.split(' ').filter(|w| !w.is_empty()) {
            let joined = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if width(&joined, size) <= limit(lines.len()) {
                line = joined;
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            for ch in word.chars() {
                let mut longer = line.clone();
                longer.push(ch);
                if !line.is_empty() && width(&longer, size) > limit(lines.len()) {
                    lines.push(std::mem::take(&mut line));
                    line.push(ch);
                } else {
                    line = longer;
                }
            }
        }
        lines.push(line);
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

/// The pen's font objects inside one document.
pub(super) struct PenFonts {
    text: ObjectId,
    standard: ObjectId,
    symbol: ObjectId,
}

impl PenFonts {
    /// Adds the font objects to `doc`.
    pub(super) fn add_to(doc: &mut Document) -> Self {
        let text = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
            "Encoding" => "WinAnsiEncoding",
        });
        // Without an `/Encoding`, a standard font uses `StandardEncoding`, which has the accents.
        let standard = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
        });
        let symbol = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Symbol",
        });
        Self {
            text,
            standard,
            symbol,
        }
    }

    /// Adds the pen's fonts to a `/Font` resource dictionary.
    pub(super) fn register(&self, fonts: &mut Dictionary) {
        fonts.set(Face::Text.resource_name(), self.text);
        fonts.set(Face::Standard.resource_name(), self.standard);
        fonts.set(Face::Symbol.resource_name(), self.symbol);
    }

    /// A resource dictionary holding only the pen's fonts.
    pub(super) fn resources(&self) -> Dictionary {
        let mut fonts = Dictionary::new();
        self.register(&mut fonts);
        dictionary! { "Font" => fonts }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn lowered_digits_keep_their_meaning() {
        for (text, drawn) in [
            ("log\u{2082}8", "log_2 8"),
            ("101\u{2082}", "101_2"),
            ("x\u{2081} + x\u{2081}\u{2082}", "x_1 + x_12"),
            ("H\u{2082}SO\u{2084}", "H2SO4"),
            ("Ca(OH)\u{2082} + CO\u{2082}", "Ca(OH)2 + CO2"),
            ("V\u{2081}", "V_1"),
        ] {
            assert_eq!(super::normalize(text), drawn);
        }
    }

    use super::{normalize, show, undrawable, width, wrap};

    #[test]
    fn draws_accents_greek_and_math_but_not_japanese() {
        for text in [
            "Élève à Köln, ¿qué?",
            "Łódź, Gdańsk, Ağrı, Őz",
            "π ≈ 3.14, x ≤ −2, √2",
        ] {
            assert!(undrawable(&normalize(text)).is_empty(), "{text}");
            assert!(width(text, 10.0) > 20.0);
        }
        assert_eq!(undrawable("東京 is 東"), vec!['東', '京']);
    }

    #[test]
    fn exponents_keep_their_meaning() {
        assert_eq!(normalize("x² + y³"), "x² + y³");
        assert_eq!(normalize("10⁻⁶ and x⁴"), "10^-6 and x^4");
        assert_eq!(normalize("H₂O"), "H2O");
    }

    #[test]
    fn wrapping_keeps_every_letter_and_every_width() {
        let text = "one two three Donaudampfschifffahrt four";
        let lines = wrap(text, 10.0, &[60.0, 40.0]);
        assert!(width(&lines[0], 10.0) <= 60.0);
        assert!(lines[1..].iter().all(|l| width(l, 10.0) <= 40.0));
        assert_eq!(lines.concat().replace(' ', ""), text.replace(' ', ""));
    }

    #[test]
    fn composed_letters_advance_by_their_own_width_and_copy_as_themselves() {
        let mut out = String::new();
        show(&mut out, "ź", 10.0);
        // Back from the end of the z, over it, then to the end of the letter.
        assert!(out.contains("[<7A> 417] TJ 0.00 Ts [<C2> -84] TJ"), "{out}");
        assert!(out.contains("/ActualText <FEFF017A>"));
        assert!(!out.contains("zacute"));
    }

    #[test]
    fn mixed_fonts_switch_and_close_each_run() {
        let mut out = String::new();
        show(&mut out, "aπb", 12.0);
        assert_eq!(out.matches("Tj").count(), 3);
        assert_eq!(out.matches('<').count(), out.matches('>').count());
        assert!(out.contains("/HwSymbol 12.00 Tf <70>"));
    }
}
