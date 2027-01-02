//! Numbers written as words, such as `thirty-four`, `quatre-vingt-onze` or `三十四`.
//!
//! Only the languages of the bundled examples are read. The word for one is left alone because it
//! is also the article, and so are ordinals, fractions and round words such as `hundreds`.

use super::text::{Norm, is_cjk};
use crate::language::{Detected, Lang, detect};

/// Longest word examined. German joins whole numbers into one word.
const MAX_WORD: usize = 64;

/// A spelled number: character range, value and decimals.
pub(super) type Spelled = (usize, usize, f64, i32);

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Add(u32),
    Hundred,
    Scale(f64),
    And,
    Point,
}

/// Finds every number written in words.
pub(super) fn spelled(text: &Norm) -> Vec<Spelled> {
    let plain: String = text.low.iter().collect();
    match detect(&plain) {
        Detected::Known(Lang::Ja) => east_asian(&text.low, Lang::Ja),
        Detected::Known(Lang::Ko) => east_asian(&text.low, Lang::Ko),
        Detected::Known(lang) => latin(&text.low, &[lang]),
        // `once` is eleven in Spanish, `six` is six in English and French. When the language is
        // unclear, a word has to mean the same in every language that knows it.
        Detected::Unclear => latin(&text.low, &[Lang::En, Lang::Es, Lang::Fr, Lang::De]),
        Detected::Other => Vec::new(),
    }
}

struct Word {
    start: usize,
    end: usize,
    text: String,
}

fn latin(low: &[char], langs: &[Lang]) -> Vec<Spelled> {
    let mut words: Vec<Word> = Vec::new();
    let mut i = 0;
    while i < low.len() {
        if !low[i].is_alphabetic() {
            i += 1;
            continue;
        }
        let start = i;
        while low.get(i).is_some_and(|c| c.is_alphabetic()) {
            i += 1;
        }
        let in_name = start > 0 && (low[start - 1].is_ascii_digit() || low[start - 1] == '_');
        let text = if i - start > MAX_WORD || in_name {
            String::new()
        } else {
            low[start..i]
                .iter()
                .collect::<String>()
                .replace('\u{df}', "ss")
        };
        words.push(Word {
            start,
            end: i,
            text,
        });
    }
    let mut out = Vec::new();
    let mut k = 0;
    while k < words.len() {
        let found = langs
            .iter()
            .filter_map(|lang| number_at(low, &words, k, *lang))
            .max_by_key(|(used, _)| *used);
        if let Some((used, number)) = found {
            out.push(number);
            k += used;
        } else {
            k += 1;
        }
    }
    if langs.len() > 1 {
        out.retain(|(start, end, _, _)| {
            let word: String = low[*start..*end].iter().collect();
            !matches!(word.as_str(), "once" | "elf" | "mil" | "sept" | "dix")
        });
    }
    out
}

/// Reads one number from word `k` on. Returns how many words it took.
fn number_at(low: &[char], words: &[Word], k: usize, lang: Lang) -> Option<(usize, Spelled)> {
    let part = |j: usize| words.get(j).and_then(|w| meaning(&w.text, lang));
    let joined = |j: usize| {
        words[j - 1].end < words[j].start
            && low[words[j - 1].end..words[j].start]
                .iter()
                .all(|c| matches!(c, ' ' | '-'))
            && words[j].start - words[j - 1].end <= 2
    };
    let follows = || matches!(part(k + 1), Some(Part::Add(_))) && joined(k + 1);
    if !may_start(low, &words[k], part(k)?, lang, follows) {
        return None;
    }
    // `total` holds finished thousands, `cur` the group being read, `low_part` its last two digits.
    let (mut total, mut cur, mut low_part) = (0f64, 0u32, 0u32);
    let (mut last, mut decimals) = (k, String::new());
    let mut j = k;
    while j < words.len() && (j == k || joined(j)) {
        let Some(p) = part(j) else { break };
        match p {
            // `zero zero one` is a list, not one number.
            Part::Add(_) if j > k && cur == 0 && total == 0.0 => break,
            Part::Add(v) if fits_after(low_part, cur, v, lang, &words[j].text) => {
                let v = if lang == Lang::Fr && v == 20 && low_part == 4 {
                    76
                } else {
                    v
                };
                cur += v;
                low_part = (low_part + v) % 100;
            }
            Part::Hundred if (1..100).contains(&cur) => {
                cur *= 100;
                low_part = 0;
            }
            Part::Hundred if cur == 0 => cur = 100,
            Part::Scale(s) if cur > 0 || total > 0.0 || j == k => {
                total = if total > 0.0 && s > 1e3 {
                    (total + f64::from(cur)) * s
                } else {
                    total + f64::from(cur.max(1)) * s
                };
                (cur, low_part) = (0, 0);
            }
            Part::And
                if j > k
                    && and_joins(lang, low_part, cur, total)
                    && matches!(part(j + 1), Some(Part::Add(_)))
                    && joined(j + 1) =>
            {
                j += 1;
                continue;
            }
            Part::Point if j > k => {
                while let Some(Part::Add(d @ 0..=9)) = part(j + 1).filter(|_| joined(j + 1)) {
                    decimals.push_str(&d.to_string());
                    j += 1;
                    last = j;
                }
                if !decimals.is_empty()
                    && let Some(Part::Scale(s)) = part(j + 1).filter(|_| joined(j + 1))
                {
                    let value: f64 = format!("{cur}.{decimals}").parse().ok()?;
                    let end = words[j + 1].end;
                    return Some((j + 2 - k, (words[k].start, end, value * s, 0)));
                }
                break;
            }
            _ => break,
        }
        last = j;
        j += 1;
    }
    let whole = total + f64::from(cur);
    let value: f64 = format!("{whole}.{decimals}0").parse().ok()?;
    let next = words.get(last + 1).filter(|_| joined(last + 1));
    let ordinal = next.is_some_and(|w| {
        low[w.start - 1] == '-'
            && matches!(
                w.text.as_str(),
                "first"
                    | "second"
                    | "third"
                    | "fourth"
                    | "fifth"
                    | "sixth"
                    | "seventh"
                    | "eighth"
                    | "ninth"
                    | "something"
                    | "odd"
            )
    });
    (value.to_bits() != 1f64.to_bits() && !ordinal).then(|| {
        let places = i32::try_from(decimals.len()).unwrap_or(0);
        (
            last + 1 - k,
            (words[k].start, words[last].end, value, places),
        )
    })
}

/// Whether a number can begin with this word. `follows` tells whether more digits come after it.
fn may_start(
    low: &[char],
    word: &Word,
    part: Part,
    lang: Lang,
    follows: impl Fn() -> bool,
) -> bool {
    let after_digit = || {
        low[..word.start]
            .iter()
            .rev()
            .find(|c| **c != ' ')
            .is_some_and(char::is_ascii_digit)
    };
    match part {
        Part::Add(_) => true,
        // `cent dix`, `mil ochocientos`, but not `pour cent` or `110 mil`.
        Part::Hundred => follows() && !after_digit(),
        Part::Scale(s) => s < 1e6 && matches!(lang, Lang::Es | Lang::Fr) && !after_digit(),
        Part::And | Part::Point => false,
    }
}

/// Whether `v` can follow the digits read so far: `twenty` then `three`, not `three` then `four`.
fn fits_after(low_part: u32, cur: u32, v: u32, lang: Lang, word: &str) -> bool {
    if low_part == 0 {
        return cur == 0 || v < 100 && v > 0;
    }
    let after_tens = low_part >= 20 && low_part.is_multiple_of(10);
    after_tens && (1..10).contains(&v)
        || lang == Lang::Fr
            && (matches!(low_part, 60 | 80) && (10..20).contains(&v)
                // `dix-sept`, `dix-huit`, `dix-neuf`.
                || low_part == 10 && (7..10).contains(&v)
                || low_part == 4 && word.starts_with("vingt"))
}

fn and_joins(lang: Lang, low_part: u32, cur: u32, total: f64) -> bool {
    match lang {
        Lang::En => low_part == 0 && (cur > 0 || total > 0.0),
        _ => low_part >= 20 && low_part.is_multiple_of(10),
    }
}

fn meaning(word: &str, lang: Lang) -> Option<Part> {
    let listed = |list: &[(&str, u32)]| {
        list.iter()
            .find(|(w, _)| *w == word)
            .map(|(_, v)| Part::Add(*v))
    };
    match lang {
        Lang::En => match word {
            "hundred" => Some(Part::Hundred),
            "thousand" => Some(Part::Scale(1e3)),
            "million" => Some(Part::Scale(1e6)),
            "billion" => Some(Part::Scale(1e9)),
            "and" => Some(Part::And),
            "point" => Some(Part::Point),
            _ => listed(ENGLISH),
        },
        Lang::Es => match word {
            "mil" => Some(Part::Scale(1e3)),
            "millon" | "millones" => Some(Part::Scale(1e6)),
            "y" => Some(Part::And),
            "coma" | "punto" => Some(Part::Point),
            "ciento" => Some(Part::Hundred),
            _ => listed(SPANISH),
        },
        Lang::Fr => match word {
            "cent" | "cents" => Some(Part::Hundred),
            "mille" => Some(Part::Scale(1e3)),
            "million" | "millions" => Some(Part::Scale(1e6)),
            "milliard" | "milliards" => Some(Part::Scale(1e9)),
            "et" => Some(Part::And),
            "virgule" => Some(Part::Point),
            _ => listed(FRENCH),
        },
        Lang::De => match word {
            "million" | "millionen" => Some(Part::Scale(1e6)),
            "milliarde" | "milliarden" => Some(Part::Scale(1e9)),
            "komma" => Some(Part::Point),
            _ => german(word, 0).map(Part::Add),
        },
        Lang::Ja | Lang::Ko => None,
    }
}

const ENGLISH: &[(&str, u32)] = &[
    ("zero", 0),
    ("one", 1),
    ("two", 2),
    ("three", 3),
    ("four", 4),
    ("five", 5),
    ("six", 6),
    ("seven", 7),
    ("eight", 8),
    ("nine", 9),
    ("ten", 10),
    ("eleven", 11),
    ("twelve", 12),
    ("thirteen", 13),
    ("fourteen", 14),
    ("fifteen", 15),
    ("sixteen", 16),
    ("seventeen", 17),
    ("eighteen", 18),
    ("nineteen", 19),
    ("twenty", 20),
    ("thirty", 30),
    ("forty", 40),
    ("fifty", 50),
    ("sixty", 60),
    ("seventy", 70),
    ("eighty", 80),
    ("ninety", 90),
];

const SPANISH: &[(&str, u32)] = &[
    ("cero", 0),
    ("un", 1),
    ("uno", 1),
    ("una", 1),
    ("dos", 2),
    ("tres", 3),
    ("cuatro", 4),
    ("cinco", 5),
    ("seis", 6),
    ("siete", 7),
    ("ocho", 8),
    ("nueve", 9),
    ("diez", 10),
    ("once", 11),
    ("doce", 12),
    ("trece", 13),
    ("catorce", 14),
    ("quince", 15),
    ("dieciseis", 16),
    ("diecisiete", 17),
    ("dieciocho", 18),
    ("diecinueve", 19),
    ("veinte", 20),
    ("veintiun", 21),
    ("veintiuno", 21),
    ("veintiuna", 21),
    ("veintidos", 22),
    ("veintitres", 23),
    ("veinticuatro", 24),
    ("veinticinco", 25),
    ("veintiseis", 26),
    ("veintisiete", 27),
    ("veintiocho", 28),
    ("veintinueve", 29),
    ("treinta", 30),
    ("cuarenta", 40),
    ("cincuenta", 50),
    ("sesenta", 60),
    ("setenta", 70),
    ("ochenta", 80),
    ("noventa", 90),
    ("cien", 100),
    ("doscientos", 200),
    ("doscientas", 200),
    ("trescientos", 300),
    ("trescientas", 300),
    ("cuatrocientos", 400),
    ("cuatrocientas", 400),
    ("quinientos", 500),
    ("quinientas", 500),
    ("seiscientos", 600),
    ("seiscientas", 600),
    ("setecientos", 700),
    ("setecientas", 700),
    ("ochocientos", 800),
    ("ochocientas", 800),
    ("novecientos", 900),
    ("novecientas", 900),
];

const FRENCH: &[(&str, u32)] = &[
    ("zero", 0),
    ("un", 1),
    ("une", 1),
    ("deux", 2),
    ("trois", 3),
    ("quatre", 4),
    ("cinq", 5),
    ("six", 6),
    ("sept", 7),
    ("huit", 8),
    ("neuf", 9),
    ("dix", 10),
    ("onze", 11),
    ("douze", 12),
    ("treize", 13),
    ("quatorze", 14),
    ("quinze", 15),
    ("seize", 16),
    ("vingt", 20),
    ("vingts", 20),
    ("trente", 30),
    ("quarante", 40),
    ("cinquante", 50),
    ("soixante", 60),
    ("septante", 70),
    ("huitante", 80),
    ("nonante", 90),
];

/// Value of a German number word below one million, which is written as one word.
fn german(word: &str, depth: usize) -> Option<u32> {
    const UNITS: &[(&str, u32)] = &[
        ("null", 0),
        ("ein", 1),
        ("eins", 1),
        ("eine", 1),
        ("zwei", 2),
        ("drei", 3),
        ("vier", 4),
        ("funf", 5),
        ("fuenf", 5),
        ("sechs", 6),
        ("sieben", 7),
        ("acht", 8),
        ("neun", 9),
        ("zehn", 10),
        ("elf", 11),
        ("zwolf", 12),
        ("zwoelf", 12),
        ("dreizehn", 13),
        ("vierzehn", 14),
        ("funfzehn", 15),
        ("fuenfzehn", 15),
        ("sechzehn", 16),
        ("siebzehn", 17),
        ("achtzehn", 18),
        ("neunzehn", 19),
        ("zwanzig", 20),
        ("dreissig", 30),
        ("vierzig", 40),
        ("funfzig", 50),
        ("fuenfzig", 50),
        ("sechzig", 60),
        ("siebzig", 70),
        ("achtzig", 80),
        ("neunzig", 90),
    ];
    if depth > 4 {
        return None;
    }
    if let Some((_, v)) = UNITS.iter().find(|(w, _)| *w == word) {
        return Some(*v);
    }
    for (mark, size, limit) in [("tausend", 1000, 1000), ("hundert", 100, 10)] {
        if let Some((a, b)) = word.split_once(mark) {
            let count = if a.is_empty() {
                1
            } else {
                german(a, depth + 1)?
            };
            let b = b.strip_prefix("und").unwrap_or(b);
            let rest = if b.is_empty() {
                0
            } else {
                german(b, depth + 1)?
            };
            return (count < limit && rest < size).then_some(count * size + rest);
        }
    }
    let (unit, tens) = word.split_once("und")?;
    let (unit, tens) = (german(unit, depth + 1)?, german(tens, depth + 1)?);
    ((1..10).contains(&unit) && tens >= 20 && tens.is_multiple_of(10)).then_some(unit + tens)
}

/// Value of one numeral character: a digit below 10, or a power of ten.
fn numeral(c: char, lang: Lang) -> Option<u32> {
    let list: &[(char, u32)] = match lang {
        Lang::Ja => &[
            ('\u{3007}', 0),
            ('\u{4e00}', 1),
            ('\u{4e8c}', 2),
            ('\u{4e09}', 3),
            ('\u{56db}', 4),
            ('\u{4e94}', 5),
            ('\u{516d}', 6),
            ('\u{4e03}', 7),
            ('\u{516b}', 8),
            ('\u{4e5d}', 9),
            ('\u{5341}', 10),
            ('\u{767e}', 100),
            ('\u{5343}', 1_000),
            ('\u{4e07}', 10_000),
            ('\u{5104}', 100_000_000),
        ],
        _ => &[
            ('\u{c601}', 0),
            ('\u{c77c}', 1),
            ('\u{c774}', 2),
            ('\u{c0bc}', 3),
            ('\u{c0ac}', 4),
            ('\u{c624}', 5),
            ('\u{c721}', 6),
            ('\u{ce60}', 7),
            ('\u{d314}', 8),
            ('\u{ad6c}', 9),
            ('\u{c2ed}', 10),
            ('\u{bc31}', 100),
            ('\u{cc9c}', 1_000),
            ('\u{b9cc}', 10_000),
            ('\u{c5b5}', 100_000_000),
        ],
    };
    list.iter().find(|(d, _)| *d == c).map(|(_, v)| *v)
}

fn east_asian(low: &[char], lang: Lang) -> Vec<Spelled> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < low.len() {
        if !is_cjk(low[i]) && low[i] != '\u{3007}' {
            i += 1;
            continue;
        }
        if lang == Lang::Ko
            && let Some((end, value)) = native_korean(low, i)
        {
            out.push((i, end, value, 0));
            i = end;
            continue;
        }
        let run: Vec<u32> = low[i..]
            .iter()
            .take(24)
            .map_while(|c| numeral(*c, lang))
            .collect();
        if run.is_empty() {
            i += 1;
            continue;
        }
        let (start, mut end) = (i, i + run.len());
        i = end;
        let before = start.checked_sub(1).map(|k| low[k]);
        let after: String = low[end..].iter().take(6).collect();
        let has_unit = run.iter().any(|v| *v >= 10);
        let percent = ["%", "\u{30d1}\u{30fc}\u{30bb}"]
            .iter()
            .any(|p| after.starts_with(p));
        let counted = match lang {
            Lang::Ja => {
                // `数十` is vague and `二十世紀` names a century.
                let vague = before.is_some_and(|c| {
                    c.is_ascii_digit() || matches!(c, '\u{6570}' | '\u{4f55}' | '\u{5e7e}')
                });
                let counter =
                    after.starts_with(['\u{3064}', '\u{500b}', '\u{672c}', '\u{5339}', '\u{679a}']);
                !vague
                    && !after.starts_with("\u{4e16}\u{7d00}")
                    && (run.len() > 1 && has_unit && run[0] < 10_000
                        || run.contains(&0) && run.len() > 1
                        || percent
                        || counter)
            }
            // Single syllables and word endings such as `십시오` are not numbers.
            _ => {
                !before.is_some_and(char::is_alphanumeric)
                    && run.len() > 1
                    && run.iter().any(|v| matches!(v, 10 | 100 | 1_000))
                    && !after.starts_with('\u{c2dc}')
            }
        };
        let Some(value) = counted.then(|| numeral_value(&run)).flatten() else {
            continue;
        };
        let mut decimals = String::new();
        if lang == Lang::Ja && matches!(low.get(end), Some('\u{30fb}' | '\u{70b9}')) {
            decimals = low[end + 1..]
                .iter()
                .map_while(|c| numeral(*c, lang).filter(|v| *v < 10))
                .map(|d| d.to_string())
                .collect();
            if !decimals.is_empty() {
                end += 1 + decimals.len();
                i = end;
            }
        }
        if let Ok(value) = format!("{value}.{decimals}0").parse() {
            out.push((
                start,
                end,
                value,
                i32::try_from(decimals.len()).unwrap_or(0),
            ));
        }
    }
    out
}

/// Value of a run such as `四千八百` or, without powers of ten, `二〇一〇`.
fn numeral_value(run: &[u32]) -> Option<u64> {
    if run.iter().all(|v| *v < 10) {
        return run.iter().try_fold(0u64, |sum, d| {
            sum.checked_mul(10)?.checked_add(u64::from(*d))
        });
    }
    let (mut total, mut group, mut digit) = (0u64, 0u64, 0u64);
    for v in run.iter().map(|v| u64::from(*v)) {
        if v < 10 {
            digit = v;
        } else if v < 10_000 {
            group += digit.max(1) * v;
            digit = 0;
        } else {
            total += (group + digit).max(1).checked_mul(v)?;
            (group, digit) = (0, 0);
        }
    }
    Some(total + group + digit)
}

/// Native Korean numbers from three to ninety-nine at a word start, before a space or a counter.
fn native_korean(low: &[char], start: usize) -> Option<(usize, f64)> {
    const TENS: &[(&str, u32)] = &[
        ("\u{c5f4}", 10),
        ("\u{c2a4}\u{bb3c}", 20),
        ("\u{c11c}\u{b978}", 30),
        ("\u{b9c8}\u{d754}", 40),
        ("\u{c270}", 50),
        ("\u{c608}\u{c21c}", 60),
        ("\u{c77c}\u{d754}", 70),
        ("\u{c5ec}\u{b4e0}", 80),
        ("\u{c544}\u{d754}", 90),
    ];
    const ONES: &[(&str, u32)] = &[
        ("\u{d558}\u{b098}", 1),
        ("\u{d55c}", 1),
        ("\u{b458}", 2),
        ("\u{b450}", 2),
        ("\u{c14b}", 3),
        ("\u{c138}", 3),
        ("\u{b137}", 4),
        ("\u{b124}", 4),
        ("\u{b2e4}\u{c12f}", 5),
        ("\u{c5ec}\u{c12f}", 6),
        ("\u{c77c}\u{acf1}", 7),
        ("\u{c5ec}\u{b35f}", 8),
        ("\u{c544}\u{d649}", 9),
    ];
    if start > 0 && low[start - 1].is_alphanumeric() {
        return None;
    }
    let text: String = low[start..].iter().take(8).collect();
    let find = |rest: &str, list: &[(&str, u32)]| {
        list.iter()
            .find(|(w, _)| rest.starts_with(w))
            .map(|(w, v)| (w.len(), *v))
    };
    let (mut at, mut value) = find(&text, TENS).unwrap_or((0, 0));
    if let Some((len, one)) = find(&text[at..], ONES) {
        at += len;
        value += one;
    }
    let rest = text[at..].trim_start_matches(' ');
    let counter = [
        "\u{ac1c}",
        "\u{ba85}",
        "\u{b9c8}\u{b9ac}",
        "\u{c0b4}",
        "\u{bc88}",
        "\u{ad8c}",
    ]
    .iter()
    .any(|c| rest.starts_with(c));
    (value > 1 && counter).then(|| (start + text[..at].chars().count(), f64::from(value)))
}

#[cfg(test)]
mod tests {
    use super::{Norm, spelled};

    fn values(text: &str) -> Vec<f64> {
        spelled(&Norm::new(text)).iter().map(|n| n.2).collect()
    }

    #[test]
    fn numbers_are_read_in_each_language() {
        for (text, wanted) in [
            (
                "The city has one hundred and four of the forty-eight hundred homes.",
                &[104.0, 4800.0][..],
            ),
            (
                "It rose by twenty-six point five percent, to two point four million.",
                &[26.5, 2_400_000.0],
            ),
            ("The twenty-first student is one of the best.", &[]),
            (
                "El pueblo tiene mil ochocientos vecinos y dos millones de olivos.",
                &[1800.0, 2_000_000.0],
            ),
            ("El por ciento de la suma es doscientos diez.", &[210.0]),
            (
                "Les quatre-vingt-dix-sept élèves et les soixante et onze autres.",
                &[97.0, 71.0],
            ),
            (
                "Il y a dix-neuf cas dans les villes et sur la route.",
                &[19.0],
            ),
            ("Le taux est de dix-huit virgule quatre pour cent.", &[18.4]),
            (
                "Die zweitausendfünfhundert und die dreihundertzwölf Seiten.",
                &[2500.0, 312.0],
            ),
            (
                "Das sind zwei Millionen und die hundertprozentige Lösung.",
                &[2_000_000.0],
            ),
            (
                "割合は二十六・五パーセントで、二〇一〇年の三つの町にある。",
                &[26.5, 2010.0, 3.0],
            ),
            ("二十世紀の一般の人は十分に数十の例を知っていた。", &[]),
            (
                "학생 스물다섯 명과 이천오백만 원이 있다.",
                &[25.0, 25_000_000.0],
            ),
            ("안녕히 가십시오. 어서 오십시오.", &[]),
            ("seven", &[7.0]),
            ("once", &[]),
            (
                "Ogni gatto di casa ha sei vite e non sette per il mondo.",
                &[],
            ),
        ] {
            assert_eq!(values(text), wanted, "{text}");
        }
    }

    #[test]
    fn repeated_number_words_are_read_in_reasonable_time() {
        for text in [
            "zero ".repeat(60_000) + "one of the two",
            "hundred million ".repeat(30_000),
            "\u{4e00}".repeat(60_000) + "\u{306e}",
            "und".repeat(20_000) + " der die das",
            "one hundred ".repeat(30_000),
        ] {
            let started = std::time::Instant::now();
            let _ = values(&text);
            assert!(started.elapsed().as_secs() < 20);
        }
    }
}
