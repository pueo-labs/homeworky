//! Which of the languages homeworky has word lists for a text is written in.

use crate::helpers::fold_latin_diacritics;

/// Longest text looked at.
const MAX_CHARS: usize = 20_000;

/// A language with word lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lang {
    En,
    Es,
    Fr,
    De,
    Ja,
    Ko,
}

/// Result of [`detect`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Detected {
    /// Clearly one of the supported languages.
    Known(Lang),
    /// Clearly another language or script.
    Other,
    /// Too little text to tell.
    Unclear,
}

/// Frequent short words. Single letters are left out because homework is full of variables.
const COMMON: &[(Option<Lang>, &[&str])] = &[
    (
        Some(Lang::En),
        &[
            "the", "and", "of", "is", "to", "in", "that", "with", "for", "are", "each", "your",
            "was", "this", "how", "from", "by", "on",
        ],
    ),
    (
        Some(Lang::Es),
        &[
            "el", "la", "los", "las", "de", "que", "en", "una", "con", "para", "por", "del", "se",
            "su", "un", "al", "es", "sobre",
        ],
    ),
    (
        Some(Lang::Fr),
        &[
            "le", "la", "les", "des", "et", "est", "une", "dans", "pour", "avec", "du", "au",
            "que", "sur", "un", "de", "en", "par", "sont",
        ],
    ),
    (
        Some(Lang::De),
        &[
            "der", "die", "das", "und", "ist", "von", "mit", "eine", "den", "fur", "zu", "im",
            "auf", "sie", "ein", "des", "dem", "aus",
        ],
    ),
    // Italian
    (
        None,
        &[
            "il", "di", "che", "per", "della", "una", "con", "del", "sono", "nel", "gli", "alla",
            "non", "dei", "delle", "un", "sul", "nella", "la", "le", "tuo",
        ],
    ),
    // Portuguese
    (
        None,
        &[
            "um", "uma", "nao", "que", "do", "da", "em", "para", "com", "no", "na", "dos", "das",
            "os", "as", "sobre", "ao", "voce",
        ],
    ),
    // Dutch
    (
        None,
        &[
            "het", "een", "van", "de", "niet", "met", "en", "voor", "zijn", "op", "dat", "je",
        ],
    ),
    // Swedish, Danish, Norwegian
    (
        None,
        &[
            "och", "att", "det", "som", "en", "ett", "ar", "av", "og", "er", "pa", "til", "om",
        ],
    ),
    // Polish, Turkish, Vietnamese and Indonesian, by their most frequent words
    (None, &["nie", "jest", "sie", "na", "oraz", "do", "jak"]),
    (None, &["bir", "ve", "bu", "icin", "ile", "bir"]),
    (None, &["yang", "dan", "di", "dari", "untuk", "dengan"]),
];

/// Tells the language of `text` from its script and its most frequent words.
pub(crate) fn detect(text: &str) -> Detected {
    let (mut kana, mut han, mut hangul, mut latin, mut other) = (0u32, 0u32, 0u32, 0u32, 0u32);
    for c in text.chars().take(MAX_CHARS).filter(|c| c.is_alphabetic()) {
        match c as u32 {
            0x3040..=0x30FF => kana += 1,
            0x3400..=0x4DBF | 0x4E00..=0x9FFF => han += 1,
            0x1100..=0x11FF | 0xAC00..=0xD7AF => hangul += 1,
            0x0000..=0x024F | 0x1E00..=0x1EFF => latin += 1,
            _ => other += 1,
        }
    }
    // Formulas, code and names put many Latin letters into any worksheet.
    let fifth = (kana + han + hangul + latin + other).div_ceil(5);
    if fifth == 0 {
        return Detected::Unclear;
    }
    if hangul >= fifth && hangul > kana {
        return Detected::Known(Lang::Ko);
    }
    if kana > 0 && kana + han >= fifth {
        return Detected::Known(Lang::Ja);
    }
    if han >= fifth || other >= fifth {
        return Detected::Other;
    }
    let folded: String =
        fold_latin_diacritics(&text.chars().take(MAX_CHARS).collect::<String>()).replace('ß', "ss");
    let mut votes = vec![0u32; COMMON.len()];
    for word in folded.split(|c: char| !c.is_alphabetic()) {
        for (vote, (_, list)) in votes.iter_mut().zip(COMMON) {
            *vote += u32::from(list.contains(&word));
        }
    }
    let most = votes.iter().copied().max().unwrap_or(0);
    let mut best = votes
        .iter()
        .zip(COMMON)
        .filter(|(v, _)| **v == most)
        .map(|(_, (lang, _))| *lang);
    match (most, best.next(), best.next()) {
        (1.., Some(Some(lang)), None) => Detected::Known(lang),
        (1.., Some(None), None) => Detected::Other,
        _ => Detected::Unclear,
    }
}

#[cfg(test)]
mod tests {
    use super::{Detected, Lang, detect};

    #[test]
    fn scripts_and_frequent_words_tell_the_language() {
        for (text, lang) in [
            ("The cat sat on the mat.", Lang::En),
            ("Resuelve la ecuación y escribe el resultado.", Lang::Es),
            ("Calculez la moyenne des trois valeurs.", Lang::Fr),
            ("Berechnen Sie die Masse und das Volumen.", Lang::De),
            ("次の関数 `f(x) = x^2` を微分せよ。", Lang::Ja),
            ("다음 함수 `binary_search` 를 작성하세요.", Lang::Ko),
        ] {
            assert_eq!(detect(text), Detected::Known(lang), "{text}");
        }
        for text in [
            "Scrivi un tema sull'importanza della lettura nella vita dei giovani.",
            "Elabore uma redação sobre os desafios da educação no Brasil.",
            "请写一篇议论文，谈谈你对网络学习的看法。",
            "Напишите сочинение о роли природы в романе.",
        ] {
            assert_eq!(detect(text), Detected::Other, "{text}");
        }
        for text in ["", "3x + 5 = 11", "List three planets."] {
            assert_eq!(detect(text), Detected::Unclear, "{text}");
        }
    }
}
