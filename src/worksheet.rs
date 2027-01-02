//! Which assignments are short school worksheets, and which of their parts a draft answers.
//!
//! A worksheet may skip research, planning and refinement (see
//! `docs/eval/wave113-quality-measurement.md`), so the answer here is yes only on positive
//! evidence: a school level that is recognized, a language with word lists, and a recognizably
//! short answer in every part. Anything unknown is treated as long work.

use crate::helpers::{extract_length_bounds, fold_latin_diacritics};
use crate::language::{Detected, Lang, detect};
use crate::profile::EducationLevel;
use crate::schema::{RequirementTask, Requirements};

/// Most parts a worksheet may have before it is drafted in sections.
const MAX_PARTS: usize = 8;
/// Longest worksheet text, in estimated tokens, answered in one call.
const MAX_TOKENS: u64 = 1_200;
/// Longest text one part may ask for, in words.
const MAX_PART_WORDS: u64 = 120;

/// Returns `true` for a school worksheet whose parts each have their own short answer: no length,
/// citation or heading rules for the whole, no proof, and nothing that asks for connected writing.
#[must_use]
pub fn is_short_worksheet(reqs: &Requirements, assignment: &str, level: &EducationLevel) -> bool {
    let rules = &reqs.format_rules;
    (1..=MAX_PARTS).contains(&crate::pairing::question_count(&reqs.tasks))
        && rules.word_count_min.is_none()
        && rules.word_count_max.is_none()
        && rules.page_count_min.is_none()
        && rules.page_count_max.is_none()
        && rules.citation_style.is_none()
        && rules.required_headings.is_empty()
        && crate::routes::estimate_prompt_tokens(assignment) <= MAX_TOKENS
        && is_school_level(level)
        && stated_levels(assignment).all(|l| is_school_text(&l))
        && asks_only_short_answers(&reqs.tasks, assignment)
}

fn is_school_level(level: &EducationLevel) -> bool {
    match level {
        EducationLevel::Grade(n) => (1..=12).contains(n),
        EducationLevel::Custom(text) => is_school_text(text),
        _ => false,
    }
}

/// Levels that the assignment itself states, as in `Level: PhD`.
fn stated_levels(assignment: &str) -> impl Iterator<Item = String> + '_ {
    const LABELS: &[&str] = &[
        "level",
        "grade level",
        "education level",
        "course level",
        "nivel",
        "niveau",
        "livello",
        "stufe",
        "\u{5b66}\u{5e74}",
        "\u{30ec}\u{30d9}\u{30eb}",
        "\u{d559}\u{b144}",
        "\u{c218}\u{c900}",
        "\u{5e74}\u{7ea7}",
    ];
    assignment.lines().filter_map(|line| {
        let line = fold_latin_diacritics(line).replace('\u{ff1a}', ":");
        let (label, value) = line.split_once(':')?;
        let trim = |s: &str| s.trim_matches(['*', '#', '-', ' ', '_', '`']).to_owned();
        LABELS
            .contains(&trim(label).as_str())
            .then(|| trim(value))
            .filter(|v| !v.is_empty())
    })
}

/// Enough on their own.
const SCHOOLS: &[&str] = &[
    "kindergarten",
    "elementary",
    "primary",
    "secondary",
    "primaria",
    "secundaria",
    "bachillerato",
    "lycee",
    "terminale",
    "seconde",
    "gymnasium",
    "realschule",
    "hauptschule",
    "grundschule",
    "oberstufe",
    "mittelstufe",
];
/// Need a number from 1 to 12 beside them.
const YEARS: &[&str] = &[
    "grade", "grader", "year", "klasse", "grado", "curso", "class",
];
const ALSO: &[&str] = &[
    "school",
    "high",
    "middle",
    "honors",
    "honours",
    "ap",
    "ib",
    "student",
    "students",
    "level",
    "de",
    "du",
    "collegial",
    "biology",
    "chemistry",
    "physics",
    "math",
    "maths",
    "mathematics",
    "algebra",
    "geometry",
    "science",
    "english",
    "history",
    "spanish",
    "french",
    "german",
    "reading",
    "escuela",
    "ecole",
    "generale",
    "stem",
    "humanities",
];
const ORDINALS: &[&str] = &[
    "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth",
    "eleventh", "twelfth",
];
const ASIAN: &[&str] = &[
    "\u{5c0f}\u{5b66}\u{6821}",
    "\u{5c0f}\u{5b66}",
    "\u{4e2d}\u{5b66}\u{6821}",
    "\u{4e2d}\u{5b66}",
    "\u{9ad8}\u{7b49}\u{5b66}\u{6821}",
    "\u{9ad8}\u{6821}",
    "\u{cd08}\u{b4f1}\u{d559}\u{ad50}",
    "\u{c911}\u{d559}\u{ad50}",
    "\u{ace0}\u{b4f1}\u{d559}\u{ad50}",
];
const ASIAN_YEARS: &[&str] = &[
    "\u{5e74}\u{751f}",
    "\u{5e74}",
    "\u{751f}",
    "\u{7b2c}",
    "\u{d559}\u{b144}",
    "\u{d559}\u{c0dd}",
];

/// Whether every word of a level description belongs to primary or secondary school.
fn is_school_text(raw: &str) -> bool {
    let text = fold_latin_diacritics(raw);
    if text.chars().any(crate::quality::is_cjk) {
        return is_asian_school_text(text);
    }
    let named = ["high school", "middle school"]
        .iter()
        .any(|s| text.contains(s));
    let (mut school, mut year, mut number) = (named, false, false);
    for word in text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        let digits = word.trim_end_matches(|c: char| c.is_alphabetic());
        let ending = &word[digits.len()..];
        let counted = matches!(ending, "" | "st" | "nd" | "rd" | "th" | "o" | "e" | "eme")
            && digits.parse::<u8>().is_ok_and(|n| (1..=12).contains(&n));
        if counted || ORDINALS.contains(&word) {
            number = true;
        } else if SCHOOLS.contains(&word) {
            school = true;
        } else if YEARS.contains(&word) {
            year = true;
        } else if !ALSO.contains(&word) {
            return false;
        }
    }
    school || year && number
}

fn is_asian_school_text(text: String) -> bool {
    let mut rest = text;
    let before = rest.len();
    for school in ASIAN {
        rest = rest.replace(school, " ");
    }
    let named = rest.len() != before;
    for year in ASIAN_YEARS {
        rest = rest.replace(year, " ");
    }
    named
        && rest.chars().all(|c| {
            c.is_whitespace()
                || c.is_ascii_digit()
                || matches!(c, '\u{ff10}'..='\u{ff19}')
                || matches!(
                    c,
                    '\u{4e00}' | '\u{4e8c}' | '\u{4e09}' | '\u{56db}' | '\u{4e94}' | '\u{516d}'
                )
        })
}

/// Word lists of one language. An entry ending in `*` matches any word that starts with it, and
/// one with a space or in an unspaced script matches anywhere.
struct Lists {
    lang: Lang,
    /// Requests whose answer is short by nature.
    short: &'static [&'static str],
    /// Requests that need `value` after them to be short, such as `write the number`.
    write: &'static [&'static str],
    value: &'static [&'static str],
    /// Requests for connected writing or reasoning, short only with a stated small size.
    open: &'static [&'static str],
    /// Small sizes.
    size: &'static [&'static str],
}

const LISTS: &[Lists] = &[
    Lists {
        lang: Lang::En,
        short: &[
            "calculate",
            "compute",
            "solve",
            "convert",
            "simplify",
            "find",
            "round",
            "count",
            "add",
            "subtract",
            "multiply",
            "divide",
            "fill in",
            "choose",
            "circle",
            "select",
            "multiple choice",
            "multiple-choice",
            "match",
            "label",
            "list",
            "sort",
            "underline",
            "true or false",
            "how many",
            "how much",
        ],
        write: &[
            "write",
            "state",
            "give",
            "what is",
            "what are",
            "name",
            "identify",
            "determine",
        ],
        value: &[
            "number",
            "letter",
            "answer",
            "answers",
            "total",
            "sum",
            "difference",
            "product",
            "quotient",
            "fraction",
            "percentage",
            "percent",
            "decimal",
            "equation",
            "formula",
            "ratio",
            "perimeter",
            "area",
            "volume",
            "length",
            "mass",
            "mean",
            "median",
            "mode",
            "range",
            "slope",
            "probability",
            "word",
            "units",
        ],
        open: &[
            "write",
            "compose",
            "draft",
            "explain*",
            "describe*",
            "discuss*",
            "analyz*",
            "analys*",
            "argu*",
            "compare",
            "comparing",
            "contrast*",
            "justif*",
            "interpret*",
            "evaluate",
            "assess*",
            "critiqu*",
            "critically",
            "examine*",
            "investigat*",
            "research",
            "explor*",
            "respond",
            "reflect*",
            "persuad*",
            "defend",
            "consider",
            "summar*",
            "create",
            "invent",
            "design",
            "imagine",
            "tell",
            "outline",
            "report",
        ],
        size: &[
            "one sentence",
            "two sentences",
            "three sentences",
            "a sentence",
            "one short sentence",
            "two short sentences",
            "one clear sentence",
            "two clear sentences",
            "two or three sentences",
            "one or two sentences",
            "1-2 sentences",
            "2-3 sentences",
            "a few words",
            "one word",
            "short table",
            "3-row",
            "2-row",
            "4-row",
        ],
    },
    Lists {
        lang: Lang::Es,
        short: &[
            "calcula",
            "calcule",
            "resuelve",
            "resuelva",
            "halla",
            "halle",
            "completa",
            "complete",
            "elige",
            "elija",
            "selecciona",
            "seleccione",
            "seleccion multiple",
            "opcion multiple",
            "cuantos",
            "cuantas",
            "cuanto",
            "cuanta",
            "une",
            "relaciona",
            "enumera",
            "convierte",
            "suma",
            "resta",
            "rodea",
            "verdadero o falso",
        ],
        write: &["escribe", "escriba", "indica", "indique", "da", "cual es"],
        value: &[
            "numero",
            "letra",
            "respuesta",
            "resultado",
            "total",
            "suma",
            "fraccion",
            "porcentaje",
            "area",
            "perimetro",
            "palabra",
        ],
        open: &[
            "escrib*",
            "redact*",
            "explic*",
            "describ*",
            "analiz*",
            "argument*",
            "compara",
            "comparar",
            "compare",
            "comparen",
            "justifi*",
            "coment*",
            "discut*",
            "desarroll*",
            "reflexion*",
            "resum*",
            "opina",
            "inventa",
            "crea",
            "imagina",
            "elabor*",
            "interpret*",
            "valora",
        ],
        size: &[
            "una frase",
            "dos frases",
            "tres frases",
            "una oracion",
            "dos oraciones",
            "tres oraciones",
            "una palabra",
            "pocas palabras",
        ],
    },
    Lists {
        lang: Lang::Fr,
        short: &[
            "calcule",
            "calculez",
            "calculer",
            "resous",
            "resolvez",
            "resoudre",
            "trouve",
            "trouvez",
            "complete",
            "completez",
            "choisis",
            "choisissez",
            "coche",
            "cochez",
            "relie",
            "reliez",
            "entoure",
            "entourez",
            "combien",
            "convertis",
            "convertissez",
            "qcm",
            "choix multiple",
            "choix multiples",
            "vrai ou faux",
        ],
        write: &[
            "ecris",
            "ecrivez",
            "indique",
            "indiquez",
            "donne",
            "donnez",
            "quel est",
            "quelle est",
        ],
        value: &[
            "nombre",
            "lettre",
            "reponse",
            "resultat",
            "total",
            "somme",
            "fraction",
            "pourcentage",
            "aire",
            "perimetre",
            "mot",
        ],
        open: &[
            "ecri*",
            "redig*",
            "expliqu*",
            "decri*",
            "analys*",
            "argument*",
            "compare",
            "comparez",
            "comparer",
            "justifi*",
            "comment*",
            "discut*",
            "developp*",
            "resum*",
            "imagin*",
            "invent*",
            "interpret*",
            "raconte*",
            "dissert*",
            "montre*",
        ],
        size: &[
            "une phrase",
            "deux phrases",
            "trois phrases",
            "un mot",
            "quelques mots",
            "une ligne",
            "deux lignes",
        ],
    },
    Lists {
        lang: Lang::De,
        short: &[
            "berechne",
            "berechnen",
            "lose",
            "losen",
            "loese",
            "loesen",
            "wahle",
            "wahlen",
            "waehle",
            "waehlen",
            "kreuze",
            "kreuzen",
            "ordne",
            "ordnen",
            "verbinde",
            "verbinden",
            "wie viele",
            "wie viel",
            "wandle",
            "wandeln",
            "auswahlaufgabe",
            "multiple choice",
            "lucken",
            "luecken",
            "zahle",
            "richtig oder falsch",
        ],
        write: &[
            "schreibe",
            "schreiben",
            "gib",
            "geben",
            "nenne",
            "nennen",
            "bestimme",
            "bestimmen",
        ],
        value: &[
            "zahl",
            "buchstaben",
            "antwort",
            "ergebnis",
            "summe",
            "bruch",
            "prozentsatz",
            "flache",
            "umfang",
            "wort",
        ],
        open: &[
            "schreib*",
            "verfass*",
            "erklar*",
            "erklaer*",
            "erlauter*",
            "erlaeuter*",
            "beschreib*",
            "analysier*",
            "argumentier*",
            "vergleich*",
            "begrund*",
            "begruend*",
            "diskutier*",
            "eroerter*",
            "erorter*",
            "interpretier*",
            "beurteil*",
            "bewert*",
            "fasse",
            "erzahl*",
            "erzaehl*",
            "stelle",
            "stellen",
        ],
        size: &[
            "einem satz",
            "zwei satzen",
            "zwei saetzen",
            "drei satzen",
            "drei saetzen",
            "ein satz",
            "zwei satze",
            "zwei saetze",
            "einem wort",
        ],
    },
    Lists {
        lang: Lang::Ja,
        short: &[
            "\u{9078}\u{629e}",
            "\u{9078}\u{3079}",
            "\u{9078}\u{3073}",
            "\u{8a08}\u{7b97}",
            "\u{6c42}\u{3081}",
            "\u{7a7a}\u{6b04}\u{3092}\u{57cb}\u{3081}",
            "\u{7a74}\u{57cb}\u{3081}",
            "\u{8868}\u{306b}\u{307e}\u{3068}\u{3081}",
            "\u{6570}\u{3048}",
            "\u{3044}\u{304f}\u{3064}",
        ],
        write: &[],
        value: &[],
        open: &[
            "\u{8ad6}\u{3058}",
            "\u{8aac}\u{660e}\u{305b}\u{3088}",
            "\u{8aac}\u{660e}\u{3057}",
            "\u{8ff0}\u{3079}",
            "\u{66f8}\u{3051}",
            "\u{66f8}\u{3044}\u{3066}",
            "\u{66f8}\u{304d}\u{306a}\u{3055}\u{3044}",
            "\u{8003}\u{5bdf}",
            "\u{8003}\u{3048}\u{3092}",
            "\u{611f}\u{60f3}",
            "\u{4f5c}\u{6210}\u{305b}\u{3088}",
            "\u{4f5c}\u{6210}\u{3057}",
        ],
        size: &[
            "1\u{6587}",
            "2\u{6587}",
            "3\u{6587}",
            "\u{4e00}\u{6587}",
            "\u{4e8c}\u{6587}",
            "\u{77ed}\u{3044}\u{8aac}\u{660e}\u{3092}",
        ],
    },
    Lists {
        lang: Lang::Ko,
        short: &[
            "\u{ac1d}\u{ad00}\u{c2dd}",
            "\u{c120}\u{d0dd}",
            "\u{ace0}\u{b974}",
            "\u{acc4}\u{c0b0}",
            "\u{ad6c}\u{d558}",
            "\u{ad6c}\u{d55c}",
            "\u{be48}\u{ce78}",
            "\u{ba87} \u{ac1c}",
        ],
        write: &[],
        value: &[],
        open: &[
            "\u{c124}\u{ba85}",
            "\u{c11c}\u{c220}",
            "\u{b17c}\u{c220}",
            "\u{b17c}\u{d558}",
            "\u{c4f0}",
            "\u{c368}",
            "\u{c791}\u{c131}",
            "\u{be44}\u{ad50}",
            "\u{bd84}\u{c11d}",
            "\u{c0dd}\u{ac01}",
            "\u{c774}\u{c720}",
        ],
        size: &[
            "\u{d55c} \u{bb38}\u{c7a5}",
            "\u{b450} \u{bb38}\u{c7a5}",
            "\u{c138} \u{bb38}\u{c7a5}",
            "1\u{bb38}\u{c7a5}",
            "2\u{bb38}\u{c7a5}",
            "3\u{bb38}\u{c7a5}",
        ],
    },
];

/// Questions whose answer is an explanation, unless the options to choose from are given.
const REASONS: &[&str] = &[
    "why",
    "how does",
    "how did",
    "how do",
    "por que crees",
    "pourquoi",
    "warum",
    "\u{306a}\u{305c}",
];

/// Words that make the whole assignment long work wherever they stand: proofs, and the names of
/// extended writing in every language we know a word for.
const LONG_WORK: &[&str] = &[
    "write about",
    "a letter to",
    "letter to the",
    "letter to your",
    "you letter",
    "cover letter",
    "carta a",
    "carta al",
    "una carta",
    "une lettre",
    "einen brief",
    "prove",
    "proves",
    "proof",
    "proofs",
    "proving",
    "show that",
    "derive",
    "derivation",
    "essay*",
    "paragraphs",
    "pages",
    "report",
    "reports",
    "policy brief",
    "literature review",
    "critique*",
    "research paper",
    "term paper",
    "rfc",
    "proposal*",
    "thesis",
    "dissertation*",
    "presentation",
    "speech",
    "in depth",
    "in-depth",
    "in detail",
    "at length",
    "detailed",
    "ensayo*",
    "informe",
    "informes",
    "revision",
    "redaccion*",
    "parrafos",
    "paginas",
    "demuestr*",
    "demostr*",
    "essai*",
    "rapport",
    "rapports",
    "compte rendu",
    "expose",
    "redaction*",
    "paragraphes",
    "demontr*",
    "preuve",
    "recurrence",
    "aufsatz",
    "aufsatze",
    "erorterung*",
    "bericht",
    "berichte",
    "referat",
    "absatze",
    "seiten",
    "beweis*",
    "tema",
    "saggio",
    "relazione",
    "dimostra*",
    "redacao",
    "dissertacao",
    "prova que",
    "\u{5c0f}\u{8ad6}\u{6587}",
    "\u{4f5c}\u{6587}",
    "\u{8b70}\u{8ad6}\u{6587}",
    "\u{8bae}\u{8bba}\u{6587}",
    "\u{30ec}\u{30dd}\u{30fc}\u{30c8}",
    "\u{8a3c}\u{660e}",
    "\u{8bc1}\u{660e}",
    "\u{5e30}\u{7d0d}\u{6cd5}",
    "\u{c5d0}\u{c138}\u{c774}",
    "\u{bcf4}\u{ace0}\u{c11c}",
    "\u{b17c}\u{c220}",
    "\u{b17c}\u{c124}\u{bb38}",
    "\u{c99d}\u{ba85}",
];

/// Whether `text` holds `term`, as a whole word where the script has words.
fn holds(text: &str, term: &str) -> bool {
    let (term, open_end) = match term.strip_suffix('*') {
        Some(t) => (t, true),
        None => (term, false),
    };
    let spaced = !term.chars().any(crate::quality::is_cjk);
    let wordy = |c: char| c.is_alphanumeric() && !crate::quality::is_cjk(c);
    text.match_indices(term).any(|(at, _)| {
        !spaced
            || !text[..at].ends_with(wordy)
                && (open_end || !text[at + term.len()..].starts_with(wordy))
    })
}

fn any(text: &str, terms: &[&str]) -> bool {
    terms.iter().any(|t| holds(text, t))
}

/// The text a request is made in: no rubric rows or quoted passages.
fn requests(text: &str) -> String {
    let folded = fold_latin_diacritics(text)
        .replace(['\u{201c}', '\u{201d}'], "\"")
        .replace('\u{2013}', "-");
    let mut out = String::new();
    for line in folded.lines() {
        if line.trim_start().starts_with('|') {
            continue;
        }
        for (k, part) in line.split('"').enumerate() {
            // An unclosed quotation mark hides nothing.
            if k % 2 == 0 || k == line.matches('"').count() {
                out.push_str(part);
                out.push(' ');
            }
        }
        out.push('\n');
    }
    out
}

/// Pieces of a request that are judged on their own.
fn clauses(text: &str) -> Vec<String> {
    text.replace(" then ", "\n")
        .replace("\u{3002}", "\n")
        .replace(['?', ';', '!'], "\n")
        .replace(". ", "\n")
        .lines()
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty())
        .collect()
}

/// A request for one value: `write the number`, `state the exact fraction`.
fn asks_for_value(clause: &str, lists: &Lists) -> bool {
    lists.write.iter().any(|verb| {
        clause.match_indices(verb).any(|(at, _)| {
            clause[at + verb.len()..]
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
                .take(4)
                .any(|w| lists.value.contains(&w))
        }) && holds(clause, verb)
    })
}

/// Whether a clause asks for connected writing without a small stated size. `choice` says that the
/// clause belongs to a part with options.
fn is_open(clause: &str, choice: bool) -> bool {
    let bounded = LISTS
        .iter()
        .any(|l| any(clause, l.size) || asks_for_value(clause, l));
    !bounded && (!choice && any(clause, REASONS) || LISTS.iter().any(|l| any(clause, l.open)))
}

fn asks_only_short_answers(tasks: &[RequirementTask], assignment: &str) -> bool {
    let language = detect(assignment);
    let all = requests(assignment);
    if language == Detected::Other || any(&fold_latin_diacritics(assignment), LONG_WORK) {
        return false;
    }
    let spoken = |l: &&Lists| match language {
        Detected::Known(lang) => l.lang == lang || l.lang == Lang::En,
        _ => true,
    };
    let small_text = |text: &str| {
        let bounds = extract_length_bounds(text);
        match (bounds.word_min, bounds.word_max) {
            (None, None) => Some(false),
            (_, Some(most)) if most <= MAX_PART_WORDS => Some(true),
            // Too long, or a minimum with no upper end.
            _ => None,
        }
    };
    let mut bounded_parts: Vec<String> = Vec::new();
    let mut choices: Vec<String> = Vec::new();
    for task in tasks {
        let text = requests(&task.description);
        match small_text(&task.description) {
            None => return false,
            Some(true) => {
                bounded_parts.extend(clauses(&text));
                continue;
            }
            Some(false) => {}
        }
        let options = has_options(&text);
        if options {
            choices.extend(clauses(&text));
        }
        let known_short = options
            || text.contains("____")
            || LISTS.iter().filter(spoken).any(|l| {
                any(&text, l.short)
                    || clauses(&text)
                        .iter()
                        .any(|c| any(c, l.size) || asks_for_value(c, l))
            });
        if !known_short {
            return false;
        }
    }
    let belongs = |clause: &str, parts: &[String]| {
        parts
            .iter()
            .any(|p| p.contains(clause) || p.len() >= 12 && clause.contains(p.as_str()))
    };
    // Instructions between the parts count too, so every request in the text is looked at.
    clauses(&all)
        .iter()
        .filter(|c| !belongs(c, &bounded_parts))
        .all(|c| !is_open(c, belongs(c, &choices)))
}

/// Whether a part lists answers to choose from. Lettered questions, as in `a) Why ...?`, are not
/// options.
fn has_options(text: &str) -> bool {
    text.find("a)").is_some_and(|at| {
        let rest = &text[at..];
        rest.contains("b)") && rest.contains("c)") && !rest.contains(['?', '\u{ff1f}'])
    })
}

/// Words before the number of a part.
const PART_LABELS: &[&str] = &[
    "part",
    "question",
    "problem",
    "task",
    "exercise",
    "answer",
    "q",
    "no",
    "parte",
    "pregunta",
    "ejercicio",
    "problema",
    "respuesta",
    "partie",
    "exercice",
    "tache",
    "reponse",
    "teil",
    "aufgabe",
    "frage",
    "antwort",
    "\u{554f}",
    "\u{554f}\u{984c}",
    "\u{8ab2}\u{984c}",
    "\u{7b2c}",
    "\u{bb38}\u{c81c}",
    "\u{acfc}\u{c81c}",
    "\u{bb38}\u{d56d}",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    /// A heading, bold text or a label such as `Part 2`.
    Strong,
    /// A list number at the start of a line.
    Bare,
    /// A number inside a line. It may end an answer, but it does not start one.
    Inline,
}

/// A place in the draft where the answer to a numbered part begins.
struct Marker {
    number: u64,
    /// Where its line content starts, and where the answer text starts.
    at: usize,
    body: usize,
    kind: Mark,
}

/// Reads a part number at the start of `text`, as in `2.`, `(3)`, `**2)**`, `### Part 4` or
/// `Question 1:`. Returns the number, where the answer starts, and whether it is marked strongly.
/// `Step 2` is not a part.
fn part_number(text: &str) -> Option<(u64, usize, bool)> {
    let lead = text.trim_start_matches(['#', '*', '>', '-', '(', ' ', '_', '\u{3010}', '\u{ff08}']);
    let decorated =
        text.trim_start().starts_with(['#', '*']) && !text.trim_start().starts_with("* ");
    let word_len = lead
        .find(|c: char| !c.is_alphabetic())
        .unwrap_or(lead.len());
    let label = fold_latin_diacritics(&lead[..word_len]);
    let labelled = PART_LABELS.contains(&label.as_str());
    if word_len > 0 && !labelled {
        return None;
    }
    let digits_at = lead[word_len..].trim_start_matches(['.', ' ']);
    let digits = digits_at.len()
        - digits_at
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .len();
    let number = digits_at.get(..digits)?.parse().ok()?;
    let rest = &digits_at[digits..];
    let mut after = rest.chars();
    let closed = match after.next() {
        None => true,
        Some('.' | ')' | ':' | '\u{ff0e}' | '\u{ff09}' | '\u{3001}' | '\u{3011}') => {
            !after.next().is_some_and(|c| c.is_ascii_digit())
        }
        Some(c) => (labelled || text.trim_start().starts_with('#')) && !c.is_alphanumeric(),
    };
    closed.then(|| (number, text.len() - rest.len(), labelled || decorated))
}

fn markers(draft: &str) -> Vec<Marker> {
    let mut out: Vec<Marker> = Vec::new();
    let mut start = 0;
    for line in draft.split_inclusive('\n') {
        // An indented number belongs to a list inside an answer.
        let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
        if indent < 2 {
            if let Some((number, body, strong)) = part_number(line) {
                out.push(Marker {
                    number,
                    at: start,
                    body: start + body,
                    kind: if strong { Mark::Strong } else { Mark::Bare },
                });
            }
            // `2. I do not know. 3. TODO`: a later number in the line ends the answer before it.
            // It starts none itself, since `x is 1 or 2.` looks the same.
            for (at, _) in line.match_indices(' ') {
                let next = out.last().map_or(0, |m| m.number + 1);
                if let Some((number, body, _)) = part_number(&line[at + 1..])
                    && number == next
                    && line[at + 1..].starts_with(|c: char| c.is_ascii_digit())
                {
                    out.push(Marker {
                        number,
                        at: start + at,
                        body: start + at + 1 + body,
                        kind: Mark::Inline,
                    });
                }
            }
        }
        start += line.len();
    }
    out
}

/// Whether `answer` says something, rather than being empty, a heading, or an admission.
fn is_answer(answer: &str, task: &RequirementTask) -> bool {
    const PLACEHOLDERS: &[&str] = &[
        "todo",
        "tbd",
        "n/a",
        "i do not know",
        "i don't know",
        "don't know",
        "not sure",
        "no answer",
        "not answered",
        "unanswered",
        "skipped",
        "skip this",
        "to be completed",
        "cannot answer",
        "can't answer",
        "left blank",
        "no se",
        "no lo se",
        "sin respuesta",
        "je ne sais pas",
        "sans reponse",
        "weiss nicht",
        "weiss ich nicht",
        "keine antwort",
        "\u{308f}\u{304b}\u{308a}\u{307e}\u{305b}\u{3093}",
        "\u{308f}\u{304b}\u{3089}\u{306a}\u{3044}",
        "\u{5206}\u{304b}\u{3089}\u{306a}\u{3044}",
        "\u{5206}\u{304b}\u{308a}\u{307e}\u{305b}\u{3093}",
        "\u{672a}\u{56de}\u{7b54}",
        "\u{baa8}\u{b974}",
    ];
    let plain = fold_latin_diacritics(answer)
        .replace('\u{2019}', "'")
        .replace('\u{df}', "ss");
    let words: Vec<&str> = plain
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '\'' | '/')))
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .collect();
    if words.is_empty() || words.len() <= 12 && any(&words.join(" "), PLACEHOLDERS) {
        return false;
    }
    let heading = fold_latin_diacritics(
        task.description
            .split_once([':', '\u{ff1a}'])
            .map_or("", |(title, _)| title),
    );
    let heading: Vec<&str> = heading
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '\'' | '/')))
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .collect();
    words != heading
}

/// Positions of the questions on a worksheet that the draft gives no labeled answer to.
#[must_use]
pub fn unanswered_parts(reqs: &Requirements, draft: &str) -> Vec<u64> {
    // Labels other than 1, 2, 3 are looked up as they are printed.
    let counted = |t: &RequirementTask| {
        t.label.as_ref().is_none_or(|l| {
            l.sub.is_none() && l.number.as_deref() == Some(t.number.to_string().as_str())
        })
    };
    if !reqs.tasks.iter().all(counted) {
        let paired = crate::pairing::pair(&reqs.tasks, draft);
        return reqs
            .tasks
            .iter()
            .zip(paired.answers)
            .filter(|(_, answer)| answer.is_none())
            .map(|(task, _)| task.number)
            .collect();
    }
    let mut marks = markers(draft);
    // A bare number that comes back belongs to a list inside an answer. Which one is the answer
    // cannot be told, so only the clearly marked parts count.
    let repeated = marks.iter().enumerate().any(|(k, m)| {
        m.kind == Mark::Bare
            && marks[..k]
                .iter()
                .any(|n| n.kind == Mark::Bare && n.number == m.number)
    });
    if repeated {
        let first = marks.first().map(|m| m.at);
        marks.retain(|m| m.kind == Mark::Strong || Some(m.at) == first);
    }
    reqs.tasks
        .iter()
        .filter(|task| {
            !marks.iter().enumerate().any(|(k, m)| {
                let end = marks.get(k + 1).map_or(draft.len(), |n| n.at);
                m.number == task.number
                    && m.kind != Mark::Inline
                    && draft
                        .get(m.body..end)
                        .is_some_and(|text| is_answer(text, task))
            })
        })
        .map(|t| t.number)
        .collect()
}
