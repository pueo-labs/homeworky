//! Finds sources that a draft names but that the student's materials do not.
//!
//! Three places are read: the list of references, citations in the text such as `(Smith, 2019)`,
//! and attributions such as "according to a 2023 study". A source is known when the assignment or
//! a supplied reading names its title, its author or its address. Nothing is looked up anywhere, so
//! an unknown source may well exist.

use std::collections::HashSet;

use crate::helpers::fold_latin_diacritics;
use crate::quality::is_cjk;

/// Most draft text read, in characters.
const MAX_CHARS: usize = 400_000;
/// Most unknown sources returned.
const MAX_FOUND: usize = 40;
/// Oldest year of an author-year citation. Earlier years mark historical documents and events.
const FIRST_CITED_YEAR: u32 = 1900;
const LAST_YEAR: u32 = 2099;

/// A source the draft names that the materials do not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownSource {
    /// The exact words of the draft.
    pub excerpt: String,
}

/// Names of a reference list, without accents.
const LIST_TITLES: &[&str] = &[
    "references",
    "reference",
    "reference list",
    "bibliography",
    "works cited",
    "work cited",
    "sources",
    "source",
    "sources cited",
    "sources consulted",
    "further reading",
    "citations",
    "references bibliographiques",
    "reference bibliographique",
    "bibliographie",
    "sources bibliographiques",
    "ouvrages cites",
    "ouvrages consultes",
    "referencias",
    "referencia",
    "referencias bibliograficas",
    "bibliografia",
    "fuentes",
    "fuente",
    "fuentes consultadas",
    "obras citadas",
    "literatur",
    "literaturverzeichnis",
    "quellen",
    "quelle",
    "quellenverzeichnis",
    "quellenangaben",
    "\u{53c2}\u{8003}\u{6587}\u{732e}",
    "\u{5f15}\u{7528}\u{6587}\u{732e}",
    "\u{53c2}\u{8003}\u{8cc7}\u{6599}",
    "\u{51fa}\u{5178}",
    "\u{cc38}\u{ace0}\u{bb38}\u{d5cc}",
    "\u{cc38}\u{ace0} \u{bb38}\u{d5cc}",
    "\u{cc38}\u{ace0}\u{c790}\u{b8cc}",
    "\u{cc38}\u{ace0} \u{c790}\u{b8cc}",
    "\u{cd9c}\u{cc98}",
];

/// Words that say an entry is the student's own material.
const OWN_MATERIAL: &[&str] = &[
    "assignment",
    "provided",
    "supplied",
    "handout",
    "class notes",
    "lecture notes",
    "course packet",
    "reading packet",
    "lab manual",
    "fourni",
    "enonce",
    "polycopie",
    "proporcionad",
    "enunciado",
    "apuntes",
    "bereitgestellt",
    "aufgabenblatt",
    "arbeitsblatt",
    "\u{4ed8}\u{5c5e}",
    "\u{914d}\u{5e03}",
    "\u{6388}\u{696d}",
    "\u{c81c}\u{acf5}",
    "\u{acfc}\u{c81c}",
    "\u{c218}\u{c5c5}",
];

/// Words of a published work that a plain remark under "Sources" does not have.
const PUBLISHING: &[&str] = &[
    "press",
    "publisher",
    "publishers",
    "publishing",
    "university",
    "journal",
    "edition",
    "ed",
    "eds",
    "vol",
    "pp",
    "isbn",
    "doi",
    "editions",
    "editorial",
    "verlag",
    "presses",
    "universite",
    "universidad",
    "revista",
    "revue",
    "universitat",
    "zeitschrift",
    "pearson",
    "springer",
    "wiley",
    "elsevier",
    "routledge",
];

/// Words that are not authors even with a year beside them.
const NOT_AUTHORS: &[&str] = &[
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
    "jan",
    "feb",
    "mar",
    "apr",
    "jun",
    "jul",
    "aug",
    "sep",
    "sept",
    "oct",
    "nov",
    "dec",
    "janvier",
    "fevrier",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "aout",
    "septembre",
    "octobre",
    "novembre",
    "decembre",
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
    "januar",
    "februar",
    "marz",
    "juni",
    "juli",
    "oktober",
    "dezember",
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
    "spring",
    "summer",
    "autumn",
    "fall",
    "winter",
    "circa",
    "since",
    "document",
    "documento",
    "dokument",
    "doc",
    "source",
    "table",
    "figure",
    "fig",
    "chapter",
    "section",
    "part",
    "page",
    "version",
    "act",
    "law",
    "bill",
    "treaty",
    "constitution",
    "charter",
    "declaration",
    "amendment",
    "convention",
    "ley",
    "loi",
    "gesetz",
    "constitucion",
    "tratado",
    "traite",
    "accord",
    "accords",
    "agreement",
    "war",
    "wars",
    "battle",
    "revolution",
    "olympics",
    "election",
    "world",
    "cup",
    "guerre",
    "guerra",
    "krieg",
    "bataille",
    "batalla",
    "schlacht",
    "v",
    "vs",
    "born",
    "died",
    "ca",
    "class",
    "grade",
    "born:",
    "protocol",
    "summit",
    "crisis",
    "earthquake",
    "hurricane",
    "edict",
];

const CONNECTORS: &[&str] = &[
    "&", "and", "et", "y", "und", "e", "de", "van", "von", "der", "den", "la", "le", "del", "di",
    "da", "al", "al.",
];

/// Words of an organization's name.
const ORGANIZATIONS: &[&str] = &[
    "university",
    "institute",
    "institution",
    "organization",
    "organisation",
    "association",
    "agency",
    "bureau",
    "department",
    "ministry",
    "foundation",
    "commission",
    "administration",
    "academy",
    "universite",
    "institut",
    "agence",
    "ministere",
    "fondation",
    "observatoire",
    "universidad",
    "instituto",
    "organizacion",
    "asociacion",
    "agencia",
    "ministerio",
    "fundacion",
    "comision",
    "observatorio",
    "universitat",
    "ministerium",
    "bundesamt",
    "bundesministerium",
    "stiftung",
    "verband",
    "journal",
    "who",
    "oecd",
    "ipcc",
    "unesco",
    "unicef",
    "nasa",
    "cdc",
    "epa",
    "fao",
    "oms",
    "ocde",
    "giec",
    "insee",
    "ine",
    "onu",
    "nih",
    "fda",
    "noaa",
    "usgs",
];
const ORGANIZATIONS_CJK: &[&str] = &[
    "\u{7701}",
    "\u{5e81}",
    "\u{6a5f}\u{69cb}",
    "\u{7814}\u{7a76}\u{6240}",
    "\u{5927}\u{5b66}",
    "\u{5354}\u{4f1a}",
    "\u{767d}\u{66f8}",
    "\u{65b0}\u{805e}",
    "\u{c5f0}\u{ad6c}\u{c6d0}",
    "\u{c5f0}\u{ad6c}\u{c18c}",
    "\u{b300}\u{d559}\u{ad50}",
    "\u{d611}\u{d68c}",
    "\u{ae30}\u{ad6c}",
    "\u{d1b5}\u{acc4}\u{ccad}",
    "\u{bcf5}\u{c9c0}\u{bd80}",
    "\u{ad50}\u{c721}\u{bd80}",
    "\u{d658}\u{acbd}\u{bd80}",
];

/// Kinds of publication that a draft can point to without naming an author.
const STUDIES: &[&str] = &[
    "study",
    "studies",
    "report",
    "survey",
    "paper",
    "article",
    "census",
    "poll",
    "review",
    "meta-analysis",
    "research",
    "etude",
    "etudes",
    "rapport",
    "enquete",
    "recherche",
    "sondage",
    "estudio",
    "estudios",
    "informe",
    "encuesta",
    "articulo",
    "investigacion",
    "studie",
    "bericht",
    "umfrage",
    "untersuchung",
    "artikel",
];
const STUDIES_CJK: &[&str] = &[
    "\u{8abf}\u{67fb}",
    "\u{7814}\u{7a76}",
    "\u{5831}\u{544a}",
    "\u{8ad6}\u{6587}",
    "\u{767d}\u{66f8}",
    "\u{c5f0}\u{ad6c}",
    "\u{c870}\u{c0ac}",
    "\u{bcf4}\u{ace0}\u{c11c}",
    "\u{b17c}\u{bb38}",
];

/// Verbs that follow an author in running text.
const REPORTING: &[&str] = &[
    "found",
    "finds",
    "argues",
    "argued",
    "shows",
    "showed",
    "states",
    "stated",
    "reports",
    "reported",
    "suggests",
    "suggested",
    "notes",
    "noted",
    "claims",
    "claimed",
    "demonstrated",
    "demonstrates",
    "observed",
    "concluded",
    "concludes",
    "writes",
    "wrote",
    "explains",
    "explained",
    "proposed",
    "proposes",
    "estimates",
    "estimated",
    "describes",
    "described",
    "emphasizes",
    "highlights",
    "montre",
    "montrent",
    "affirme",
    "affirment",
    "soutient",
    "explique",
    "conclut",
    "note",
    "souligne",
    "sostiene",
    "sostienen",
    "afirma",
    "afirman",
    "senala",
    "senalan",
    "demuestra",
    "demostro",
    "concluye",
    "explica",
    "argumenta",
    "encontro",
    "zeigt",
    "zeigen",
    "argumentiert",
    "schreibt",
    "betont",
    "stellt",
    "stellen",
    "a",
    "ont",
];

/// Words that introduce a source.
const ACCORDING: &[&[&str]] = &[
    &["according", "to"],
    &["selon"],
    &["d'apres"],
    &["segun"],
    &["de", "acuerdo", "con"],
    &["laut"],
];
const ACCORDING_CJK: &[&str] = &[
    "\u{306b}\u{3088}\u{308c}\u{3070}",
    "\u{306b}\u{3088}\u{308b}\u{3068}",
    "\u{c5d0} \u{b530}\u{b974}\u{ba74}",
];
const PUBLISHED_BY: &[&[&str]] = &[
    &["by"],
    &["from"],
    &["published", "in"],
    &["publiee", "dans"],
    &["publie", "dans"],
    &["menee", "par"],
    &["publicado", "en"],
    &["realizado", "por"],
    &["veroffentlicht", "in"],
];

/// Lowercase without accents or ligatures.
fn fold(text: &str) -> String {
    fold_latin_diacritics(text)
        .replace('\u{153}', "oe")
        .replace('\u{e6}', "ae")
        .replace('\u{df}', "ss")
        .replace(['\u{2019}', '\u{2018}'], "'")
}

/// Letters and digits only, so that markup, spacing and punctuation do not matter.
fn squash(text: &str) -> String {
    fold(text).chars().filter(|c| c.is_alphanumeric()).collect()
}

fn words(text: &str) -> Vec<String> {
    fold(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

fn is_content(word: &str) -> bool {
    let long = if word.chars().any(is_cjk) { 2 } else { 4 };
    word.chars().count() >= long && !word.chars().all(|c| c.is_ascii_digit())
}

/// Text the student supplied, prepared for lookups.
pub(super) struct Known {
    squashed: String,
    words: HashSet<String>,
    /// Words written with a capital, which a surname has to match.
    capitals: HashSet<String>,
    years: HashSet<u32>,
    /// Works the materials name: titles in italics or quotation marks and bracketed document names.
    names: Vec<String>,
    /// Numbers of the supplied readings, without the assignment's own.
    source_ids: HashSet<String>,
}

impl Known {
    /// `materials` are the assignment and the supplied readings, each with its title and address.
    pub(super) fn new<'a>(
        materials: impl IntoIterator<Item = &'a str>,
        source_ids: impl IntoIterator<Item = String>,
    ) -> Self {
        let mut all = String::new();
        for text in materials {
            // The name of a course is a subject, not the title of a book.
            for line in text.lines().filter(|l| !fold(l).starts_with("course:")) {
                all.push_str(line);
                all.push('\n');
            }
        }
        let names = all
            .lines()
            .flat_map(|line| marked_spans(line).chain(bracketed(line)))
            .map(|s| squash(strip_year(s)))
            .filter(|s| s.chars().count() >= 4)
            .collect();
        Self {
            squashed: squash(&all),
            words: words(&all).into_iter().collect(),
            capitals: all
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| w.starts_with(char::is_uppercase))
                .map(fold)
                .collect(),
            years: years(&all).map(|y| y.0).collect(),
            names,
            source_ids: source_ids.into_iter().collect(),
        }
    }

    fn holds(&self, text: &str) -> bool {
        let wanted = squash(text);
        !wanted.is_empty() && self.squashed.contains(&wanted)
    }

    fn holds_words(&self, text: &str) -> bool {
        let wanted: Vec<String> = words(text).into_iter().filter(|w| is_content(w)).collect();
        !wanted.is_empty() && wanted.iter().all(|w| self.words.contains(w))
    }

    fn cites_record(&self, text: &str) -> bool {
        crate::sources::extract_cited_source_ids(text)
            .iter()
            .any(|id| self.source_ids.contains(id))
    }

    /// Whether the materials name the author, so that a year added to the name is no surprise.
    fn holds_author(&self, name: &str) -> bool {
        let first: Vec<String> = words(name)
            .into_iter()
            .filter(|w| !CONNECTORS.contains(&w.as_str()) && w.chars().count() >= 2)
            .collect();
        // Every name has to be there. One common surname could belong to anybody.
        !first.is_empty()
            && first.iter().all(|w| {
                self.capitals.contains(w) || w.chars().any(is_cjk) && self.squashed.contains(w)
            })
    }

    /// Whether the materials name the work in one entry of a reference list.
    fn holds_entry(&self, entry: &str) -> bool {
        if self.cites_record(entry) {
            return true;
        }
        let addresses: Vec<&str> = addresses(entry).collect();
        if !addresses.is_empty() {
            return addresses.iter().all(|a| self.holds(a));
        }
        let flat = squash(entry);
        if self
            .names
            .iter()
            .any(|n| n.chars().count() >= 8 && flat.contains(n))
        {
            return true;
        }
        let author = entry.split(['.', ',', '(']).next().unwrap_or_default();
        // A document the assignment supplies under its own name, such as `City Data Brief`.
        if words(author).len() >= 3 && self.holds(author) {
            return true;
        }
        let titled = |title: &str| {
            let content = words(title).iter().filter(|w| is_content(w)).count();
            let long = title.chars().filter(|c| is_cjk(*c)).count() >= 4;
            match content {
                0 => false,
                // One word such as "Chemistry" names a subject as often as a book.
                1 if !long => {
                    self.names.contains(&squash(title))
                        || self.holds(title) && self.holds_author(author)
                }
                _ => self.holds(title),
            }
        };
        let marked: Vec<&str> = marked_spans(entry).collect();
        if marked.iter().any(|t| titled(t)) {
            return true;
        }
        marked.is_empty()
            && entry
                .split(['.', ':', '(', ')'])
                .filter(|part| words(part).iter().filter(|w| is_content(w)).count() >= 2)
                .any(titled)
    }
}

/// Text inside emphasis or quotation marks.
fn marked_spans(line: &str) -> impl Iterator<Item = &str> {
    const PAIRS: &[(&str, &str)] = &[
        ("**", "**"),
        ("*", "*"),
        ("_", "_"),
        ("\"", "\""),
        ("\u{201c}", "\u{201d}"),
        ("\u{201e}", "\u{201c}"),
        ("\u{ab}", "\u{bb}"),
        ("\u{300e}", "\u{300f}"),
        ("\u{300c}", "\u{300d}"),
    ];
    PAIRS.iter().flat_map(move |(open, close)| {
        let mut rest = line;
        std::iter::from_fn(move || {
            loop {
                let at = rest.find(open)?;
                let after = &rest[at + open.len()..];
                let end = after.find(close)?;
                rest = &after[end + close.len()..];
                let inner = after[..end].trim();
                if !inner.is_empty() && !inner.starts_with('*') {
                    return Some(inner);
                }
            }
        })
    })
}

/// Text inside round brackets on one line.
fn bracketed(line: &str) -> impl Iterator<Item = &str> {
    let mut rest = line;
    std::iter::from_fn(move || {
        let at = rest.find(['(', '\u{ff08}'])?;
        let open = rest[at..].chars().next().map_or(1, char::len_utf8);
        let after = &rest[at + open..];
        // An inner bracket belongs to the text. `(Smith (2019))` is read from the inside.
        let end = after.find([')', '\u{ff09}', '(', '\u{ff08}'])?;
        let close = after[end..].chars().next();
        if matches!(close, Some('(' | '\u{ff08}')) {
            rest = &after[end..];
            return Some(&after[..0]);
        }
        rest = &after[end + close.map_or(1, char::len_utf8)..];
        Some(&after[..end])
    })
}

/// Four-digit years with their byte position.
fn years(text: &str) -> impl Iterator<Item = (u32, usize)> + '_ {
    let bytes = text.as_bytes();
    (0..bytes.len().saturating_sub(3)).filter_map(move |i| {
        let digits = bytes.get(i..i + 4)?;
        let edge = |b: Option<&u8>| b.is_none_or(|b| !b.is_ascii_digit());
        let joined = |at: Option<usize>, next: Option<usize>| {
            // `1,950` and `3.1999` are numbers, `(Smith, 2019).` is not.
            at.and_then(|a| bytes.get(a))
                .is_some_and(|b| matches!(b, b'.' | b','))
                && next
                    .and_then(|n| bytes.get(n))
                    .is_some_and(u8::is_ascii_digit)
        };
        let clean = digits.iter().all(u8::is_ascii_digit)
            && edge(i.checked_sub(1).and_then(|p| bytes.get(p)))
            && edge(bytes.get(i + 4))
            && !joined(i.checked_sub(1), i.checked_sub(2))
            && !joined(Some(i + 4), Some(i + 5));
        let year = digits
            .iter()
            .fold(0, |y, d| y * 10 + u32::from(d.wrapping_sub(b'0')));
        (clean && (1000..=LAST_YEAR).contains(&year)).then_some((year, i))
    })
}

fn strip_year(text: &str) -> &str {
    let text = text.trim();
    match years(text).last() {
        Some((_, at)) if at > 0 && text.len() - at <= 5 => {
            text[..at].trim_end_matches([' ', ',', '\u{3001}'])
        }
        _ => text,
    }
}

/// Web addresses, DOIs and ISBNs.
fn addresses(text: &str) -> impl Iterator<Item = &str> {
    let mut isbn = false;
    text.split(|c: char| {
        c.is_whitespace() || matches!(c, '<' | '>' | '"' | '|' | '\u{3002}' | '\u{3001}' | '`')
    })
    .filter_map(move |word| {
        // `[title](https://...)` and a bracket or full stop after the address.
        let word = word.rsplit_once("](").map_or(word, |(_, url)| url);
        let word = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '/');
        let low = word.to_ascii_lowercase();
        let is_isbn = isbn && low.bytes().filter(u8::is_ascii_digit).count() >= 9;
        isbn = low.starts_with("isbn") || isbn && low.len() <= 3 && !is_isbn;
        let doi = low.find("10.").is_some_and(|at| {
            low[at..].contains('/') && low[at + 3..].starts_with(|c: char| c.is_ascii_digit())
        }) && (low.starts_with("10.") || low.contains("doi"));
        let url =
            low.starts_with("http://") || low.starts_with("https://") || low.starts_with("www.");
        let placeholder = ["localhost", "127.0.0.1", "example.", "w3.org"]
            .iter()
            .any(|p| low.contains(p));
        ((url || doi || is_isbn) && !placeholder).then_some(word)
    })
}

/// Words typed in place of a source that is still missing, such as `[add your source]`.
pub(super) fn is_placeholder(inner: &str) -> bool {
    const VERBS: &[&str] = &[
        "add", "insert", "your", "fill", "enter", "ajouter", "ajoutez", "ajoute", "inserer",
        "inserez", "votre", "ton", "anadir", "anade", "agregar", "agregue", "agrega", "insertar",
        "inserte", "inserta", "incluya", "su", "tu", "einfugen", "erganzen", "eigene", "deine",
        "ihre", "quelle",
    ];
    const ANYWHERE: &[&str] = &[
        "\u{8ffd}\u{52a0}",
        "\u{8a18}\u{5165}",
        "\u{5165}\u{529b}",
        "\u{cd94}\u{ac00}",
        "\u{c785}\u{b825}",
        "einfugen",
        "erganzen",
    ];
    let low = fold(inner);
    let count = words(&low).len();
    (count >= 2 || low.chars().any(is_cjk))
        && inner.chars().count() <= 90
        && (words(&low)
            .first()
            .is_some_and(|w| VERBS.contains(&w.as_str()))
            || ANYWHERE.iter().any(|w| low.contains(w)))
}

/// Bracketed words that leave something for the student to fill in, without repeats.
pub(super) fn placeholders(draft: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in unfenced(draft) {
        let mut rest = line;
        while let Some(at) = rest.find('[') {
            let after = &rest[at + 1..];
            let Some(end) = after.find([']', '[']) else {
                break;
            };
            let (inner, link) = (&after[..end], after[end..].starts_with("]("));
            rest = &after[end..];
            if !link && is_placeholder(inner) && out.len() < MAX_FOUND {
                let found = format!("[{}]", inner.trim());
                if !out.contains(&found) {
                    out.push(found);
                }
            }
        }
    }
    out
}

/// Lines outside code blocks.
fn unfenced(text: &str) -> impl Iterator<Item = &str> {
    let mut fenced = false;
    text.lines().filter(move |line| {
        let fence = line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~");
        fenced ^= fence;
        !fenced && !fence
    })
}

fn bare_heading(line: &str) -> &str {
    line.trim()
        .trim_start_matches(|c: char| {
            matches!(c, '#' | '*' | '_' | ' ' | '.' | ')') || c.is_ascii_digit()
        })
        .trim_end_matches(['*', '_', ':', ' ', '\u{ff1a}'])
}

/// The draft split into its text and the entries of its reference list.
pub(super) struct Parts {
    pub text: String,
    pub entries: Vec<String>,
}

pub(super) fn split_references(draft: &str) -> Parts {
    let draft: String = draft.chars().take(MAX_CHARS).collect();
    let mut parts = Parts {
        text: String::new(),
        entries: Vec::new(),
    };
    let mut in_list = false;
    let mut joins = false;
    for line in unfenced(&draft) {
        let t = line.trim();
        let marked =
            t.starts_with('#') || t.starts_with("**") && t.trim_end_matches(':').ends_with("**");
        let title = bare_heading(t);
        if LIST_TITLES.contains(&fold(title).as_str()) {
            in_list = true;
            joins = false;
            continue;
        }
        if in_list && (marked || t.starts_with("---") || t.starts_with("_Draft to consider")) {
            in_list = false;
        }
        if !in_list {
            // A list on one line, such as `Source: World Bank (2023)`.
            let own_line = title.split_once([':', '\u{ff1a}']).filter(|(label, rest)| {
                LIST_TITLES.contains(&fold(label.trim_end_matches('*').trim()).as_str())
                    && !rest.trim_matches(['*', ' ']).is_empty()
            });
            if let Some((_, rest)) = own_line {
                parts.entries.extend(
                    rest.split(';')
                        .map(|e| e.trim_matches(['*', ' ']).to_owned()),
                );
                continue;
            }
            parts.text.push_str(line);
            parts.text.push('\n');
            continue;
        }
        if t.is_empty() {
            joins = false;
            continue;
        }
        let item = t
            .trim_start_matches(['-', '*', '+', '\u{2022}', '\u{30fb}'])
            .trim_start();
        let listed = item.len() < t.len()
            && (t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") || !t.is_ascii());
        let entry = if listed { item } else { t };
        // A long entry may be wrapped onto an indented line or an address of its own.
        let wrapped = joins
            && !listed
            && (line.starts_with("  ") || line.starts_with('\t') || t.starts_with("http"));
        match parts.entries.last_mut() {
            Some(last) if wrapped => {
                last.push(' ');
                last.push_str(entry);
            }
            _ => parts.entries.push(entry.to_owned()),
        }
        joins = true;
    }
    parts
}

/// Whether a line of a reference list names a work at all.
fn names_a_work(entry: &str) -> bool {
    let low = fold(entry);
    if OWN_MATERIAL.iter().any(|w| low.contains(w)) && addresses(entry).next().is_none() {
        return false;
    }
    let named = words(entry);
    let author_first = {
        let mut chars = entry.chars();
        let surname: String = chars.by_ref().take_while(|c| *c != ',').collect();
        let rest = chars.as_str().trim_start();
        !surname.contains(' ')
            && surname.starts_with(char::is_uppercase)
            && rest.starts_with(char::is_uppercase)
    };
    named.len() >= 2
        && (years(entry).any(|(y, _)| y >= 1400)
            || addresses(entry).next().is_some()
            || marked_spans(entry).next().is_some()
            || named.iter().any(|w| PUBLISHING.contains(&w.as_str()))
            || author_first)
}

/// One word of a sentence.
struct Word<'a> {
    raw: &'a str,
    /// Folded, without punctuation around it.
    low: String,
    capital: bool,
    /// Punctuation that ends a phrase follows.
    stops: bool,
    start: usize,
    end: usize,
}

fn read_words(text: &str) -> Vec<Word<'_>> {
    let mut out = Vec::new();
    let mut at = 0;
    for raw in text.split_whitespace() {
        let start = at + text[at..].find(raw).unwrap_or(0);
        at = start + raw.len();
        let core =
            raw.trim_matches(|c: char| !c.is_alphanumeric() && c != '&' && c != '(' && c != ')');
        // French and Italian write `l'Organisation` and `d'apres` as one word.
        let name = core
            .split_once(['\'', '\u{2019}'])
            .filter(|(article, rest)| article.chars().count() <= 2 && !rest.is_empty())
            .map_or(core, |(_, rest)| rest);
        let low = fold(core);
        out.push(Word {
            raw,
            low: if low == "d'apres" { low } else { fold(name) },
            capital: name.starts_with(char::is_uppercase),
            stops: raw.ends_with([',', '.', ';', ':', ')', '!', '?']),
            start,
            end: at,
        });
    }
    out
}

fn starts_with(words: &[Word], phrase: &[&str]) -> bool {
    words.len() >= phrase.len() && words.iter().zip(phrase).all(|(w, p)| w.low == *p)
}

/// Whether `name` can be the author of a citation.
fn is_author(name: &str) -> bool {
    let name = name.trim();
    if name.is_empty() || name.chars().any(|c| c.is_ascii_digit()) || name.chars().count() > 90 {
        return false;
    }
    let low = fold(name);
    if low.contains("et al") {
        return true;
    }
    if name.chars().any(is_cjk) {
        const NOT: &[&str] = &[
            "\u{5e74}",
            "\u{6708}",
            "\u{6cd5}",
            "\u{6761}\u{7d04}",
            "\u{6226}\u{4e89}",
            "\u{9769}\u{547d}",
            "\u{8cc7}\u{6599}",
            "\u{b144}",
            "\u{c804}\u{c7c1}",
            "\u{d601}\u{ba85}",
            "\u{c790}\u{b8cc}",
        ];
        return name.chars().count() <= 12 && !NOT.iter().any(|n| name.contains(n));
    }
    let parts: Vec<&str> = name.split_whitespace().collect();
    parts.len() <= 10
        && parts.iter().all(|w| {
            w.starts_with(char::is_uppercase)
                || CONNECTORS.contains(&fold(w.trim_end_matches(',')).as_str())
        })
        && !words(name)
            .iter()
            .any(|w| NOT_AUTHORS.contains(&w.as_str()))
        && words(name).iter().any(|w| w.chars().count() >= 2)
}

/// Author and year of one part of a bracket, such as `Smith, 2019, p. 4`.
fn author_year(part: &str) -> Option<(&str, u32)> {
    let mut part = part.trim();
    for lead in [
        "see ", "e.g., ", "e.g. ", "cf. ", "voir ", "vgl. ", "siehe ", "ver ",
    ] {
        part = part.strip_prefix(lead).unwrap_or(part);
    }
    let (year, at) = years(part).find(|(y, _)| (FIRST_CITED_YEAR..=LAST_YEAR).contains(y))?;
    let tail = part[at + 4..].trim_start_matches(|c: char| c.is_ascii_lowercase());
    let page = tail.trim_start_matches([',', ' ', ':']);
    let pages = ["p.", "pp.", "s.", "para", "ch", "cap", "sec"];
    let tail_fits = tail.is_empty()
        || tail.starts_with([',', ':'])
            && (page.starts_with(|c: char| c.is_ascii_digit())
                || pages
                    .iter()
                    .any(|p| page.to_ascii_lowercase().starts_with(p)));
    let name = part[..at].trim_end();
    let comma = name.ends_with([',', '\u{3001}', '\u{ff0c}']);
    let name = name.trim_end_matches([',', '\u{3001}', '\u{ff0c}', ' ']);
    let several = [" & ", " and ", " et ", " y ", " und "]
        .iter()
        .any(|c| name.contains(c));
    // `(Rio 2016)` is an event as often as `(Smith 2016)` is a citation.
    let shaped = comma || several || !page.is_empty();
    (tail_fits && shaped && is_author(name)).then_some((name, year))
}

/// A sentence or line, cut where a full stop ends it.
fn sentences(text: &str) -> Vec<&str> {
    const SHORT: &[&str] = &[
        "al", "p", "pp", "dr", "mr", "mrs", "ms", "prof", "vol", "no", "e.g", "i.e", "cf", "st",
        "ed",
    ];
    let mut out = Vec::new();
    for line in text.lines().filter(|l| !l.trim_start().starts_with('#')) {
        let mut from = 0;
        for (i, c) in line.char_indices() {
            let end = i + c.len_utf8();
            let cut = match c {
                '\u{3002}' | '\u{ff01}' | '\u{ff1f}' => true,
                '.' | '!' | '?' => {
                    let word = line[from..i].rsplit([' ', '(']).next().unwrap_or_default();
                    line[end..].starts_with(' ')
                        && !SHORT.contains(&word.to_ascii_lowercase().as_str())
                        && word.chars().count() != 1
                }
                _ => false,
            };
            if cut {
                out.push(line[from..end].trim());
                from = end;
            }
        }
        out.push(line[from..].trim());
    }
    out.retain(|s| !s.is_empty());
    out
}

/// The words of a name that starts at `words[0]`, such as `World Health Organization`.
fn name_at(words: &[Word]) -> usize {
    const INNER: &[&str] = &[
        "of", "for", "and", "&", "de", "des", "du", "la", "le", "les", "del", "para", "fur", "der",
    ];
    const ARTICLES: &[&str] = &[
        "the",
        "la",
        "le",
        "les",
        "el",
        "los",
        "las",
        "der",
        "die",
        "das",
        "dem",
        "researchers",
        "at",
        "scientists",
    ];
    let mut end = words
        .iter()
        .take_while(|w| ARTICLES.contains(&w.low.as_str()) && !w.capital)
        .count();
    let lead = end;
    while let Some(w) = words.get(end).filter(|_| end - lead < 9) {
        if !w.capital && !INNER.contains(&w.low.as_str()) {
            break;
        }
        end += 1;
        if w.stops {
            break;
        }
    }
    while end > lead && !words[end - 1].capital {
        end -= 1;
    }
    if end == lead { 0 } else { end }
}

fn shorten(sentence: &str, at: usize) -> String {
    const MAX: usize = 200;
    if sentence.chars().count() <= MAX {
        return sentence.to_owned();
    }
    let from = sentence[..at]
        .char_indices()
        .rev()
        .take(MAX / 2)
        .last()
        .map_or(0, |(i, _)| i);
    let to = sentence[at..]
        .char_indices()
        .nth(MAX / 2)
        .map_or(sentence.len(), |(i, _)| at + i);
    // Whole words, unless the script has no spaces.
    let from = if from == 0 {
        0
    } else {
        sentence[from..at].find(' ').map_or(from, |i| from + i)
    };
    let to = if to == sentence.len() {
        to
    } else {
        sentence[at..to].rfind(' ').map_or(to, |i| at + i)
    };
    format!(
        "{}{}{}",
        if from > 0 { "... " } else { "" },
        sentence[from..to].trim(),
        if to < sentence.len() { " ..." } else { "" }
    )
}

struct Finder<'a> {
    known: &'a Known,
    entries: &'a [String],
    text: &'a str,
    found: Vec<UnknownSource>,
    /// Author and year of citations already listed.
    cited: HashSet<String>,
}

impl Finder<'_> {
    fn add(&mut self, sentence: &str, at: usize) {
        let excerpt = shorten(sentence, at);
        if self.found.len() < MAX_FOUND && !self.found.iter().any(|f| f.excerpt == excerpt) {
            self.found.push(UnknownSource { excerpt });
        }
    }

    /// Whether the draft's own reference list has this author and year. The entry itself is then
    /// listed or known, so the citation adds nothing.
    fn in_list(&self, name: &str, year: u32) -> bool {
        let Some(first) = words(name).into_iter().find(|w| w.chars().count() >= 2) else {
            return false;
        };
        self.entries.iter().any(|e| {
            words(e).contains(&first) && years(e).any(|(y, _)| y == year)
                || squash(e).contains(&squash(name)) && years(e).any(|(y, _)| y == year)
        })
    }

    /// Whether the draft uses a one-word name as a place or topic of its own.
    fn is_topic(&self, name: &str) -> bool {
        !name.contains(' ')
            && !name.chars().any(is_cjk)
            && self.text.match_indices(name).any(|(i, _)| {
                let after = self.text[i + name.len()..].trim_start_matches(['\'', '\u{2019}', 's']);
                let next = after.split_whitespace().next().unwrap_or_default();
                let cites = next.starts_with('(') && next.contains(|c: char| c.is_ascii_digit())
                    || REPORTING.contains(
                        &fold(next.trim_matches(|c: char| !c.is_alphanumeric())).as_str(),
                    );
                let bracket = self.text[..i].trim_end().ends_with(['(', ';'])
                    || after.starts_with(", 1")
                    || after.starts_with(", 2")
                    || after.starts_with(" et ")
                    || after.starts_with(" and ")
                    || after.starts_with(" &");
                !cites && !bracket
            })
    }

    fn citation(&mut self, sentence: &str, at: usize, name: &str, year: u32) {
        if self.known.holds_author(name) || self.in_list(name, year) || self.is_topic(name) {
            return;
        }
        if self.cited.insert(format!("{}{year}", squash(name))) {
            self.add(sentence, at);
        }
    }

    /// `(Smith, 2019)` and `Smith (2019) found`.
    fn citations(&mut self, sentence: &str) {
        for inner in bracketed(sentence) {
            let at = inner.as_ptr() as usize - sentence.as_ptr() as usize;
            if inner.is_empty() || at > sentence.len() {
                continue;
            }
            for part in inner.split([';', '\u{ff1b}']) {
                if let Some((name, year)) = author_year(part) {
                    self.citation(sentence, at, name, year);
                }
            }
            let only_year = years(inner)
                .find(|(y, i)| *i == 0 && (FIRST_CITED_YEAR..=LAST_YEAR).contains(y))
                .filter(|_| {
                    let tail = inner[4..].trim_start_matches(|c: char| c.is_ascii_lowercase());
                    tail.is_empty() || tail.starts_with(',')
                });
            if let Some((year, _)) = only_year {
                self.narrative(sentence, at, inner.len(), year);
            }
        }
    }

    fn narrative(&mut self, sentence: &str, at: usize, len: usize, year: u32) {
        let before = read_words(sentence[..at].trim_end_matches(['(', '\u{ff08}', ' ']));
        let after = read_words(sentence.get(at + len..).unwrap_or_default());
        let mut from = before.len();
        while from > 0 && before.len() - from < 8 {
            let w = &before[from - 1];
            let joins = CONNECTORS.contains(&w.low.as_str())
                && !matches!(w.low.as_str(), "la" | "le" | "de" | "del" | "e");
            if !(w.capital || joins)
                || w.stops && from < before.len() && w.low != "al" && w.low.len() > 1
            {
                break;
            }
            from -= 1;
        }
        while from < before.len() && !before[from].capital {
            from += 1;
        }
        let Some(first) = before.get(from) else {
            return;
        };
        let name = sentence[first.start..before[before.len() - 1].end].trim();
        // A capital at the start of a sentence can be an ordinary word.
        let intro = ACCORDING
            .iter()
            .filter_map(|p| {
                (from..=from + p.len()).find_map(|i| {
                    i.checked_sub(p.len())
                        .filter(|s| starts_with(&before[*s..], p))
                })
            })
            .map(|s| s + 1)
            .next();
        let name = match intro {
            Some(i) if i >= from => before.iter().skip(i).find(|w| w.capital).map_or(name, |w| {
                sentence[w.start..before[before.len() - 1].end].trim()
            }),
            _ => name,
        };
        let verb = after
            .iter()
            .skip_while(|w| {
                w.raw
                    .trim_matches(|c: char| !c.is_alphanumeric())
                    .is_empty()
            })
            .take(2)
            .any(|w| REPORTING.contains(&w.low.as_str()) && !w.capital);
        let several = fold(name).contains("et al");
        if (several || verb || intro.is_some()) && is_author(name) {
            self.citation(sentence, first.start, name, year);
        }
    }

    /// "According to a 2023 study", "a report by the World Health Organization".
    fn attributions(&mut self, sentence: &str) {
        let list = read_words(sentence);
        let is_study = |w: &Word| STUDIES.contains(&w.low.as_str());
        for (i, w) in list.iter().enumerate() {
            let year = years(w.raw).next().map(|(y, _)| y).filter(|y| *y >= 1950);
            if let Some(year) = year.filter(|y| !self.known.years.contains(y)) {
                let own = !w.raw.starts_with('(') || i > 0;
                let after = !w.stops
                    && list[i + 1..]
                        .iter()
                        .take(4)
                        .scan(false, |stop, w| {
                            let go = !*stop;
                            *stop = w.stops;
                            go.then_some(w)
                        })
                        .any(is_study);
                let before = list[i.saturating_sub(5)..i]
                    .iter()
                    .rev()
                    .take_while(|w| !w.stops)
                    .any(is_study)
                    && list[i.saturating_sub(2)..i].iter().any(|w| {
                        matches!(
                            w.low.as_str(),
                            "in" | "from"
                                | "of"
                                | "de"
                                | "en"
                                | "von"
                                | "aus"
                                | "jahr"
                                | "im"
                                | "since"
                                | "published"
                        )
                    });
                let listed = self
                    .entries
                    .iter()
                    .any(|e| years(e).any(|(y, _)| y == year));
                if own && (after || before) && !listed {
                    self.add(sentence, w.start);
                    return;
                }
            }
            let intro = ACCORDING
                .iter()
                .find(|p| starts_with(&list[i..], p))
                .map(|p| i + p.len())
                .or_else(|| {
                    let study = list[i.saturating_sub(5)..i]
                        .iter()
                        .rev()
                        .take_while(|w| !w.stops)
                        .any(is_study);
                    PUBLISHED_BY
                        .iter()
                        .find(|p| study && starts_with(&list[i..], p))
                        .map(|p| i + p.len())
                });
            let Some(name) = intro
                .map(|from| &list[from..])
                .map(|rest| &rest[..name_at(rest)])
            else {
                continue;
            };
            let (Some(first), Some(end)) = (name.iter().find(|w| w.capital), name.last()) else {
                continue;
            };
            let organization = name
                .iter()
                .any(|w| w.capital && ORGANIZATIONS.contains(&w.low.as_str()));
            let text = &sentence[first.start..end.end];
            let listed = self
                .entries
                .iter()
                .any(|e| squash(e).contains(&squash(text)));
            if organization && !listed && !self.known.holds(text) && !self.known.holds_words(text) {
                self.add(sentence, first.start);
                return;
            }
        }
        self.attributions_cjk(sentence);
    }

    fn attributions_cjk(&mut self, sentence: &str) {
        for (year, at) in years(sentence).filter(|(y, _)| *y >= 1950) {
            let tail: String = sentence[at + 4..].chars().take(14).collect();
            let phrase = tail
                .split(['\u{3001}', '\u{3002}', ',', '.'])
                .next()
                .unwrap_or_default();
            if phrase.starts_with(['\u{5e74}', '\u{b144}'])
                && STUDIES_CJK.iter().any(|s| phrase.contains(s))
                && !self.known.years.contains(&year)
            {
                self.add(sentence, at);
                return;
            }
        }
        for cue in ACCORDING_CJK {
            let Some(at) = sentence.find(cue) else {
                continue;
            };
            let name = sentence[..at]
                .rsplit(['\u{3001}', '\u{3002}', ',', '\u{300c}', '\u{300d}'])
                .next()
                .unwrap_or_default()
                .trim();
            let core = name.split('\u{306e}').next().unwrap_or(name);
            if ORGANIZATIONS_CJK.iter().any(|o| core.contains(o)) && !self.known.holds(core) {
                self.add(sentence, at - name.len());
                return;
            }
        }
    }
}

/// Every source the draft names that is in none of the materials, in the order of the draft, the
/// reference list first.
pub(super) fn unknown_sources(known: &Known, parts: &Parts) -> Vec<UnknownSource> {
    let mut finder = Finder {
        known,
        entries: &parts.entries,
        text: &parts.text,
        found: Vec::new(),
        cited: HashSet::new(),
    };
    for entry in &parts.entries {
        let blank = entry.trim_matches(['[', ']', '.', ' ']);
        if names_a_work(entry) && !is_placeholder(blank) && !known.holds_entry(entry) {
            finder.add(entry, 0);
        }
    }
    for sentence in sentences(&parts.text) {
        for address in addresses(sentence) {
            let at = address.as_ptr() as usize - sentence.as_ptr() as usize;
            if !known.holds(address) {
                finder.add(sentence, at.min(sentence.len()));
            }
        }
        finder.citations(sentence);
        finder.attributions(sentence);
    }
    finder.found
}
