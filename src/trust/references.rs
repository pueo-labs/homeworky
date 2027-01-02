//! Finds sources that a draft names but that the student's materials do not.
//!
//! Three places are read: the list of references, citations in the text such as `(Smith, 2019)`,
//! and attributions such as "according to a 2023 study". A source is known when its author, its
//! address or its whole title, written as a title, is in the assignment or a supplied reading. A
//! title that only shares words with the topic is not known. Nothing is looked up anywhere, so an
//! unknown source may well exist.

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
    /// Whether it may just as well be a person or work the text is about, as in `Einstein (1905)`.
    pub may_be_topic: bool,
}

/// Words that make a heading the heading of a reference list, without accents.
const LIST_WORDS: &[&str] = &[
    "reference",
    "references",
    "bibliography",
    "sources",
    "source",
    "citations",
    "bibliographie",
    "referencia",
    "referencias",
    "bibliografia",
    "fuentes",
    "fuente",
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
    "\u{cc38}\u{ace0}\u{c790}\u{b8cc}",
    "\u{cd9c}\u{cc98}",
    "works",
    "work",
    "ouvrages",
    "obras",
    "further",
];
/// Words that may stand beside them. Anything else, as in `Sources of error`, makes it a topic.
const LIST_FILLERS: &[&str] = &[
    "and",
    "et",
    "y",
    "und",
    "list",
    "cited",
    "consulted",
    "cites",
    "consultes",
    "citadas",
    "consultadas",
    "bibliographiques",
    "bibliographique",
    "bibliograficas",
    "reading",
    "apa",
    "mla",
    "chicago",
    "used",
];

/// Whether a heading or label opens a list of references.
fn is_list_title(title: &str) -> bool {
    let bare = title.split(['(', '\u{ff08}']).next().unwrap_or_default();
    let all = words(bare);
    let lists = |w: &String| LIST_WORDS.contains(&w.as_str());
    let alone = matches!(
        all.as_slice(),
        [one] if matches!(one.as_str(), "works" | "work" | "ouvrages" | "obras" | "further")
    );
    !alone
        && (all.iter().any(lists)
            && all
                .iter()
                .all(|w| lists(w) || LIST_FILLERS.contains(&w.as_str()))
            || LIST_WORDS.contains(&all.concat().as_str()))
}

/// Whether the same heading may also introduce something else, such as sources of energy.
fn is_ambiguous_title(title: &str) -> bool {
    matches!(
        words(title).as_slice(),
        [one] if matches!(one.as_str(), "source" | "sources" | "fuente" | "fuentes" | "quelle" | "quellen")
    )
}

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
    "league",
    "society",
    "committee",
    "council",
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
    &["at"],
    &["of"],
    &["de"],
    &["du"],
    &["der"],
    &["von"],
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
    text: String,
    squashed: String,
    words: HashSet<String>,
    /// Words written with a capital, which a surname has to match.
    capitals: HashSet<String>,
    /// Words written without one. They are ordinary words even where a title capitalizes them.
    lowers: HashSet<String>,
    years: HashSet<u32>,
    /// Works the materials name: titles in italics or quotation marks and bracketed document names.
    names: HashSet<String>,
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
            .flat_map(|line| {
                // Bold marks a key word or a heading, not a title.
                let plain = line.replace("**", "\u{1}");
                let titles: Vec<String> = marked_spans(&plain)
                    .chain(bracketed(&plain))
                    .map(|s| squash(strip_year(s)))
                    .collect();
                titles
            })
            .filter(|s| s.chars().count() >= 4)
            .collect();
        let split = || {
            all.split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
        };
        Self {
            squashed: squash(&all),
            words: words(&all).into_iter().collect(),
            capitals: split()
                .filter(|w| w.starts_with(char::is_uppercase))
                .map(fold)
                .collect(),
            lowers: split()
                .filter(|w| w.starts_with(char::is_lowercase))
                .map(fold)
                .collect(),
            years: years(&all).map(|y| y.0).collect(),
            names,
            source_ids: source_ids.into_iter().collect(),
            text: all,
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

    /// Whether the materials name the author: every name has a capital there and none of them is
    /// also an ordinary word, as `green` is in a task about green roofs.
    fn holds_author(&self, name: &str) -> bool {
        let first: Vec<String> = words(name)
            .into_iter()
            .filter(|w| !CONNECTORS.contains(&w.as_str()) && w.chars().count() >= 2)
            .collect();
        // `City Data Brief` is the name of a document when the assignment writes it just so.
        let name = name.trim();
        if name.split_whitespace().count() >= 3
            && name
                .split_whitespace()
                .all(|w| w.starts_with(char::is_uppercase))
            && self.text.contains(name)
        {
            return true;
        }
        !first.is_empty()
            && first.iter().all(|w| {
                self.capitals.contains(w) && !self.lowers.contains(w)
                    || w.chars().any(is_cjk) && self.squashed.contains(w)
            })
    }

    /// Whether the materials give this author with another year, such as `Foner (1988)`.
    fn has_other_year(&self, name: &str, year: u32) -> bool {
        let Some(surname) = words(name).into_iter().rfind(|w| w.chars().count() >= 2) else {
            return false;
        };
        let given: Vec<u32> = self
            .text
            .lines()
            .flat_map(|line| {
                bracketed(line).filter_map(|inner| {
                    let at = inner.as_ptr() as usize - line.as_ptr() as usize;
                    let alone = inner.trim().len() == 4;
                    let (y, _) = years(inner).next()?;
                    let near: Vec<String> = words(line.get(..at)?);
                    let near = &near[near.len().saturating_sub(8)..];
                    let named = alone && near.contains(&surname)
                        || author_year(inner).is_some_and(|c| words(c.name).contains(&surname));
                    named.then_some(y)
                })
            })
            .collect();
        !given.is_empty() && !given.contains(&year)
    }

    /// Whether the materials name this work: as a marked title, or as it stands in a task about a
    /// novel, play or other book.
    fn holds_title(&self, title: &str) -> bool {
        const BOOKS: &[&str] = &[
            "novel", "book", "play", "poem", "literary", "novela", "libro", "roman", "livre",
            "buch", "gedicht", "obra",
        ];
        let title = title.trim().trim_matches(['*', '_', '"', ',', '.']);
        let main = title.split(':').next().unwrap_or(title);
        let content = words(main).iter().filter(|w| is_content(w)).count();
        let marked = |t: &str| self.names.contains(&squash(t));
        if marked(title) || content > 0 && marked(main) {
            return true;
        }
        // `an essay on the French Revolution` names a subject, `a novel such as Animal Farm` a book.
        content > 0
            && main.starts_with(char::is_uppercase)
            && main.contains(' ')
            && BOOKS.iter().any(|b| self.words.contains(*b))
            && self.text.match_indices(main).any(|(i, _)| {
                let before = fold(self.text[..i].trim_end());
                !["the", "la", "le", "der", "die", "das", "el"]
                    .iter()
                    .any(|a| before.ends_with(&format!(" {a}")))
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
        let author = entry
            .split(['.', '(', '\u{ff08}', '*', '"', '\u{201c}', '\u{300e}', ':'])
            .next()
            .unwrap_or_default();
        let surname = strip_year(author.split(',').next().unwrap_or(author));
        if self.holds_author(surname) || self.names.contains(&squash(strip_year(author))) {
            return true;
        }
        marked_spans(entry).any(|t| self.holds_title(t))
            || entry
                .split(['.', '(', ')', '\u{ff08}', '\u{ff09}'])
                .any(|t| self.holds_title(t))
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
    /// Entries under a heading such as `Sources`, which may also list sources of energy.
    unsure: Vec<String>,
}

pub(super) fn split_references(draft: &str) -> Parts {
    let draft: String = draft.chars().take(MAX_CHARS).collect();
    let mut parts = Parts {
        text: String::new(),
        entries: Vec::new(),
        unsure: Vec::new(),
    };
    let mut in_list = false;
    let mut unsure = false;
    let mut joins = false;
    let mut fenced = false;
    for line in draft.lines() {
        let t = line.trim();
        if t.starts_with("```") || t.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        let marked =
            t.starts_with('#') || t.starts_with("**") && t.trim_end_matches(':').ends_with("**");
        let title = bare_heading(t);
        // `The sources used are:` may open a list too.
        let label = t.ends_with([':', '\u{ff1a}'])
            && (2..=6).contains(&words(title).len())
            && words(title)
                .iter()
                .any(|w| LIST_WORDS.contains(&w.as_str()));
        if is_list_title(title) || label {
            in_list = true;
            unsure = !is_list_title(title) || is_ambiguous_title(title);
            joins = false;
            continue;
        }
        if in_list && (marked || t.starts_with("---") || t.starts_with("_Draft to consider")) {
            in_list = false;
        }
        if !in_list && fenced {
            continue;
        }
        if !in_list {
            // A list on one line, such as `Source: World Bank (2023)`.
            let own_line = title.split_once([':', '\u{ff1a}']).filter(|(label, rest)| {
                is_list_title(label.trim_end_matches('*').trim())
                    && !rest.trim_matches(['*', ' ']).is_empty()
            });
            if let Some((_, rest)) = own_line {
                parts.entries.extend(
                    rest.split(';')
                        .map(|e| e.trim_matches(['*', ' ']).to_owned()),
                );
                continue;
            }
            if let Some(entry) = bare_entry(t) {
                parts.entries.push(entry.to_owned());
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
        if unsure && !wrapped && !names_a_work(entry, true) {
            // Under such a heading it may as well be the text itself.
            parts.text.push_str(line);
            parts.text.push('\n');
            joins = false;
            continue;
        }
        match parts.entries.last_mut() {
            Some(last) if wrapped => {
                last.push(' ');
                last.push_str(entry);
            }
            _ => parts.entries.push(entry.to_owned()),
        }
        if unsure && let Some(last) = parts.entries.last() {
            parts.unsure.retain(|e| !last.starts_with(e.as_str()));
            parts.unsure.push(last.clone());
        }
        joins = true;
    }
    parts
}

/// A list item that is an entry without a heading above it: a surname, a first name and a marked
/// title, or several fields with a title or publisher among them and a year at the end.
fn bare_entry(line: &str) -> Option<&str> {
    let bullet = ["- ", "* ", "+ ", "\u{2022}"]
        .iter()
        .find_map(|m| line.strip_prefix(m));
    let entry = bullet.map(str::trim).or_else(|| {
        let inner = line.trim_start_matches(['[', '(', '<', '\u{3010}', '\u{ff08}']);
        let rest = inner.trim_start_matches(|c: char| c.is_ascii_digit());
        let entry = rest.trim_start_matches(['.', ')', ']', '>', '\u{3011}', '\u{ff09}']);
        let digits = inner.len() - rest.len();
        ((1..=2).contains(&digits) && entry.len() < rest.len()).then(|| entry.trim())
    })?;
    if entry.chars().count() > 300 {
        return None;
    }
    let titled = marked_spans(entry).next().is_some();
    let by = entry
        .split(['*', '"', '\u{201c}', '('])
        .next()
        .unwrap_or_default();
    let by_person = by.split_once(", ").is_some_and(|(surname, first)| {
        !surname.contains(' ')
            && first.split_whitespace().count() <= 4
            && first.trim_end().ends_with('.')
            && is_author(surname)
            && is_author(first)
    });
    let fields: Vec<&str> = entry
        .split([',', '.', '\u{3001}', '\u{ff0c}'])
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .collect();
    let dated = years(fields.last()?).any(|(y, _)| y >= 1400);
    let work = titled
        || words(entry)
            .iter()
            .any(|w| PUBLISHING.contains(&w.as_str()));
    (titled && by_person || bullet.is_none() && fields.len() >= 3 && dated && work).then_some(entry)
}

/// Whether a line of a reference list names a work at all.
fn names_a_work(entry: &str, unsure: bool) -> bool {
    let named = words(entry);
    // `Data provided in the assignment`, but not a title that holds the word.
    let lead = named.iter().take(3).cloned().collect::<Vec<_>>().join(" ");
    if OWN_MATERIAL.iter().any(|w| lead.contains(w)) && addresses(entry).next().is_none() {
        return false;
    }
    let author_first = {
        let mut chars = entry.chars();
        let surname: String = chars.by_ref().take_while(|c| *c != ',').collect();
        let rest = chars.as_str().trim_start();
        !surname.contains(' ')
            && surname.starts_with(char::is_uppercase)
            && rest.starts_with(char::is_uppercase)
    };
    if unsure {
        // An author or organization in front of a year or a title.
        let lead = entry
            .split(['(', '\u{ff08}', '.', '*', '"', '\u{201c}', '\u{300e}'])
            .next()
            .unwrap_or_default();
        let dated = years(entry).any(|(y, _)| y >= 1400);
        // `Elara Voss, Die stille Krise, Verlag Nord, 1985`.
        let (person, rest) = lead.split_once(',').unwrap_or((lead, ""));
        let fields = rest.split(',').count() >= 2
            && person.trim().contains(' ')
            && is_author(person)
            && !lead.contains(':');
        return addresses(entry).next().is_some()
            || fields && dated
            || is_author(lead)
                && (dated || marked_spans(&entry.replace("**", " ")).next().is_some());
    }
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

/// An author with a year or a page, as in `Smith, 2019, p. 4`, `Kessler 2016` or `Marlowe 42`.
struct Citation<'a> {
    name: &'a str,
    /// `None` when only a page is given.
    year: Option<u32>,
    /// Whether the form leaves little doubt: a comma after one surname, several authors, or a page
    /// after the year.
    clear: bool,
}

fn author_year(part: &str) -> Option<Citation<'_>> {
    let mut part = part.trim();
    for lead in [
        "see ", "e.g., ", "e.g. ", "cf. ", "voir ", "vgl. ", "siehe ", "ver ",
    ] {
        part = part.strip_prefix(lead).unwrap_or(part);
    }
    let Some((year, at)) = years(part).find(|(y, _)| (FIRST_CITED_YEAR..=LAST_YEAR).contains(y))
    else {
        let (name, page) = part.rsplit_once(' ')?;
        let name = name.trim_end_matches(',');
        let pages: Vec<&str> = page.split(['-', '\u{2013}']).collect();
        let fits = pages.len() <= 2
            && pages
                .iter()
                .all(|p| (1..=3).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()));
        let several = fold(name).contains("et al");
        let one = !name.contains(' ') && !crate::helpers::is_numbered_thing(name);
        return (fits && (one || several) && is_author(name)).then_some(Citation {
            name,
            year: None,
            clear: several,
        });
    };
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
    let clear = several || !page.is_empty() || comma && !name.contains(' ');
    let named = is_author(name);
    // `(Archiv der politischen Bildung, 2015)`: a body whose name has ordinary words in it.
    let count = name.split_whitespace().count();
    let body = comma
        && year >= 1950
        && (3..=8).contains(&count)
        && name.starts_with(char::is_uppercase)
        && !name.contains([',', '(', '"'])
        && !name.chars().any(|c| c.is_ascii_digit())
        && !words(name)
            .iter()
            .any(|w| NOT_AUTHORS.contains(&w.as_str()));
    (tail_fits && (named || body)).then_some(Citation {
        name,
        year: Some(year),
        clear: clear && named,
    })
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

/// Whether a sentence passes on what somebody found or said.
fn reports(list: &[Word]) -> bool {
    list.iter().enumerate().any(|(i, w)| {
        !w.capital && REPORTING.contains(&w.low.as_str())
            || ACCORDING.iter().any(|p| starts_with(&list[i..], p))
    })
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
        self.push(shorten(sentence, at), false);
    }

    fn push(&mut self, excerpt: String, may_be_topic: bool) {
        if self.found.len() < MAX_FOUND && !self.found.iter().any(|f| f.excerpt == excerpt) {
            self.found.push(UnknownSource {
                excerpt,
                may_be_topic,
            });
        }
    }

    /// Whether the draft's own reference list has this author and year. The entry itself is then
    /// listed or known, so the citation adds nothing.
    fn in_list(&self, name: &str, year: Option<u32>) -> bool {
        let Some(first) = words(name).into_iter().find(|w| w.chars().count() >= 2) else {
            return false;
        };
        self.entries.iter().any(|e| {
            (words(e).contains(&first) || squash(e).contains(&squash(name)))
                && year.is_none_or(|year| years(e).any(|(y, _)| y == year))
        })
    }

    /// Whether the draft uses the name as a place, `in Berlin`, or numbers it, `Apollo 11`.
    fn is_place_or_series(&self, name: &str) -> bool {
        const PLACES: &[&str] = &[
            "in", "at", "near", "to", "from", "en", "a", "desde", "nach", "aus", "bei",
        ];
        self.text.match_indices(name).any(|(i, _)| {
            let after = &self.text[i + name.len()..];
            let bracket =
                self.text[..i].ends_with(['(', ' ']) && self.text[..i].trim_end().ends_with('(');
            let before = self.text[..i]
                .split_whitespace()
                .next_back()
                .unwrap_or_default();
            !bracket
                && (PLACES.contains(&fold(before).as_str()) && name.split(' ').count() <= 2
                    || after
                        .strip_prefix(' ')
                        .is_some_and(|a| a.starts_with(|c: char| c.is_ascii_digit())))
        })
    }

    /// Lists a citation unless it is known. `words_of` is what to show when it may be history.
    fn citation(&mut self, sentence: &str, at: usize, cited: &Citation, words_of: &str) {
        let (name, year) = (cited.name, cited.year);
        let other_year = year.is_some_and(|y| self.known.has_other_year(name, y));
        if self.in_list(name, year)
            || !other_year && (self.known.holds_author(name) || self.is_place_or_series(name))
        {
            return;
        }
        if self.cited.insert(format!("{}{year:?}", squash(name))) {
            if cited.clear || other_year {
                self.add(sentence, at);
            } else {
                self.push(words_of.to_owned(), true);
            }
        }
    }

    /// A book or article named in the text beside a person, as in `*The Silent Tide* by Mara Kessler`.
    fn works(&mut self, sentence: &str) {
        let plain = sentence.replace("**", " ");
        for title in marked_spans(&plain) {
            let all = read_words(title);
            // Quotation marks also hold nicknames such as "War Hawks".
            let slanted = ["*", "_"]
                .iter()
                .any(|m| plain.contains(&format!("{m}{title}{m}")));
            let rest = plain.replace(title, " | ");
            let around = read_words(&rest);
            // `in his paper "Fragile Lungs"`.
            let study = around
                .iter()
                .any(|w| !w.capital && STUDIES.contains(&w.low.as_str()));
            let titled = all.len() >= if slanted || study { 2 } else { 3 }
                && all.iter().all(|w| w.capital || w.low.chars().count() <= 4)
                && all.iter().filter(|w| w.capital).count() >= 2
                && !title.ends_with(['.', '!', '?', ',']);
            if !titled || self.known.holds(title) {
                continue;
            }
            let person = around.windows(2).any(|w| {
                !w[0].stops
                    && w.iter().all(|x| x.capital && x.low.chars().count() >= 2)
                    && !NOT_AUTHORS.contains(&w[1].low.as_str())
            });
            let listed = self
                .entries
                .iter()
                .any(|e| squash(e).contains(&squash(title)));
            if (person || study || slanted && reports(&around)) && !listed {
                self.push(title.to_owned(), true);
            }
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
                if let Some(cited) = author_year(part) {
                    self.citation(sentence, at, &cited, &format!("({})", part.trim()));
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
        // `Como afirma Garcia (2019)` has the verb in front.
        let verb = verb
            || from > 0
                && REPORTING.contains(&before[from - 1].low.as_str())
                && !before[from - 1].stops;
        let several = fold(name).contains("et al");
        if (several || verb || intro.is_some()) && is_author(name) {
            let cited = Citation {
                name,
                year: Some(year),
                clear: several,
            };
            self.citation(sentence, first.start, &cited, &format!("{name} ({year})"));
        }
    }

    /// `A Harvard study found`, `Dr. Reyes at Duke University found`.
    fn named_research(&mut self, sentence: &str, list: &[Word]) {
        for (i, w) in list.iter().enumerate().skip(1) {
            let found = list[i + 1..].iter().take(3).any(|v| {
                REPORTING.contains(&v.low.as_str())
                    && !v.capital
                    && !matches!(v.low.as_str(), "a" | "note" | "notes")
            });
            if !found || w.stops && !w.raw.ends_with(',') {
                continue;
            }
            let first = if STUDIES.contains(&w.low.as_str()) && !w.capital {
                i - 1
            } else if w.capital
                && list[..=i].iter().rev().take(4).any(|o| {
                    o.capital && matches!(o.low.as_str(), "university" | "institute" | "college")
                })
            {
                list[..=i]
                    .iter()
                    .rposition(|o| !o.capital)
                    .map_or(0, |p| p + 1)
            } else {
                continue;
            };
            let name = &sentence[list[first].start..w.start.max(list[first].end)];
            // The first word of a sentence has a capital whatever it is.
            if first > 0 && list[first].capital && !self.known.holds_author(name) {
                self.add(sentence, list[first].start);
                return;
            }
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
        self.named_research(sentence, &list);
        self.organizations(sentence, &list);
        self.attributions_cjk(sentence);
    }

    /// An institution or journal in a sentence that reports something, as in `data compiled by the
    /// Harbor Institute shows`. It may also be what the text is about.
    fn organizations(&mut self, sentence: &str, list: &[Word]) {
        if !reports(list)
            || self
                .found
                .iter()
                .any(|f| sentence.contains(f.excerpt.trim_matches('.')))
        {
            return;
        }
        let joins = |w: &Word| {
            matches!(
                w.low.as_str(),
                "of" | "for"
                    | "and"
                    | "de"
                    | "del"
                    | "la"
                    | "des"
                    | "du"
                    | "d"
                    | "fur"
                    | "der"
                    | "y"
                    | "et"
            )
        };
        let mut at = 0;
        while at < list.len() {
            if !list[at].capital {
                at += 1;
                continue;
            }
            let mut end = at + 1;
            while end < list.len()
                && !list[end - 1].stops
                && (list[end].capital || joins(&list[end]))
            {
                end += 1;
            }
            while !list[end - 1].capital {
                end -= 1;
            }
            let name = &list[at..end];
            let first = name.iter().position(|w| {
                !matches!(w.low.as_str(), "the" | "el" | "la" | "le" | "die" | "das")
            });
            let named =
                name.len() >= 2 && name.iter().any(|w| ORGANIZATIONS.contains(&w.low.as_str()));
            let text = sentence[name[first.unwrap_or(0)].start..name[name.len() - 1].end]
                .trim_end_matches([',', '.', ';', ':']);
            let listed = self
                .entries
                .iter()
                .any(|e| squash(e).contains(&squash(text)));
            if named && !listed && !self.known.holds(text) {
                self.push(text.to_owned(), true);
            }
            at = end;
        }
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
        if names_a_work(entry, parts.unsure.contains(entry))
            && !is_placeholder(blank)
            && !known.holds_entry(entry)
        {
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
        finder.works(sentence);
    }
    finder.found
}
