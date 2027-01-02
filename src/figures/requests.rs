//! Deciding whether an assignment asks for a drawing.
//!
//! The words alone do not tell: "use the graph below", "draw a card" and "illustrate the theme"
//! ask for none. So each sentence is checked for a request: someone is told to draw, or to make,
//! show or use a graph that is not already there.

/// Words that ask for one kind of figure, matched as whole words in the folded assignment.
const TRIGGERS: [(&str, &[&str]); 14] = [
    (
        "number_line",
        &[
            "number line",
            "recta numerica",
            "droite graduee",
            "zahlenstrahl",
            "zahlengerade",
        ],
    ),
    ("ten_frame", &["ten frame", "ten frames", "tens frame"]),
    (
        "fractions",
        &[
            "fraction bar",
            "fraction bars",
            "fraction circle",
            "fraction circles",
            "fraction model",
            "shade the fraction",
        ],
    ),
    (
        "bar_chart",
        &[
            "bar graph",
            "bar chart",
            "bar diagram",
            "grafico de barras",
            "diagramme en barres",
            "diagramme en batons",
            "balkendiagramm",
            "saulendiagramm",
        ],
    ),
    (
        "histogram",
        &["histogram", "histograma", "histogramme", "histogramm"],
    ),
    (
        "scatter",
        &[
            "scatter plot",
            "scatterplot",
            "scatter graph",
            "scatter diagram",
            "line of best fit",
            "nuage de points",
        ],
    ),
    (
        "line_chart",
        &[
            "line graph",
            "line chart",
            "graph the data",
            "plot the data",
            "graph your data",
            "plot your data",
            "graph your results",
            "graph the results",
        ],
    ),
    (
        "plane",
        &[
            "coordinate plane",
            "coordinate grid",
            "graph the function",
            "graph the equation",
            "graph the line",
            "graph each",
            "graph the system",
            "graph the inequality",
            "plot the points",
            "plot the point",
            "plot the function",
            "sketch the graph",
            "sketch the curve",
            "graph of",
            "graph y",
            "graph f",
            "representar graficamente",
            "representacion grafica",
            "tracer la courbe",
            "courbe representative",
            "funktionsgraph",
        ],
    ),
    (
        "right_triangle",
        &["right triangle", "pythagorean", "pythagoras"],
    ),
    (
        "cycle",
        &[
            "cycle diagram",
            "life cycle",
            "water cycle",
            "rock cycle",
            "carbon cycle",
            "nitrogen cycle",
            "cell cycle",
        ],
    ),
    (
        "chain",
        &[
            "food chain",
            "flow chart",
            "flowchart",
            "flow diagram",
            "process diagram",
        ],
    ),
    (
        "timeline",
        &[
            "timeline",
            "time line",
            "linea del tiempo",
            "frise chronologique",
            "zeitstrahl",
            "zeitleiste",
        ],
    ),
    (
        "objects",
        &[
            "draw a picture to show",
            "draw pictures to show",
            "draw circles",
            "draw dots",
            "draw counters",
        ],
    ),
    (
        "triangle",
        &[
            "draw a triangle",
            "draw the triangle",
            "draw triangle",
            "sketch the triangle",
            "construct a triangle",
        ],
    ),
];

/// Words in other languages that ask for a drawing.
const OTHER_LANGUAGES: [&str; 21] = [
    "dibuja",
    "dibujar",
    "diagrama",
    "grafica",
    "grafico",
    "dessine",
    "dessiner",
    "graphique",
    "zeichne",
    "zeichnen",
    "diagramm",
    "skizze",
    "skizziere",
    "\u{56f3}\u{3092}",
    "\u{30b0}\u{30e9}\u{30d5}",
    "\u{63cf}\u{304d}\u{306a}\u{3055}\u{3044}",
    "\u{6570}\u{76f4}\u{7dda}",
    "\u{adf8}\u{b798}\u{d504}",
    "\u{adf8}\u{b9ac}",
    "\u{753b}\u{56fe}",
    "\u{56fe}\u{8868}",
];

/// Kinds named in other languages.
const FOREIGN_KINDS: [&str; 22] = [
    "recta numerica",
    "droite graduee",
    "zahlenstrahl",
    "zahlengerade",
    "grafico de barras",
    "diagramme en barres",
    "diagramme en batons",
    "balkendiagramm",
    "saulendiagramm",
    "histograma",
    "histogramme",
    "histogramm",
    "nuage de points",
    "representar graficamente",
    "representacion grafica",
    "tracer la courbe",
    "courbe representative",
    "funktionsgraph",
    "linea del tiempo",
    "frise chronologique",
    "zeitstrahl",
    "zeitleiste",
];

/// Things that are drawn. Longer names end in one of these or are listed in full.
const DRAWINGS: [&str; 34] = [
    "graph",
    "graphs",
    "chart",
    "charts",
    "diagram",
    "diagrams",
    "drawing",
    "drawings",
    "picture",
    "pictures",
    "sketch",
    "sketches",
    "illustration",
    "illustrations",
    "plot",
    "plots",
    "histogram",
    "histograms",
    "scatterplot",
    "scatterplots",
    "flowchart",
    "flowcharts",
    "timeline",
    "timelines",
    "number line",
    "number lines",
    "ten frame",
    "ten frames",
    "coordinate plane",
    "coordinate grid",
    "fraction bar",
    "fraction bars",
    "fraction circle",
    "fraction circles",
];

/// Drawings that a student fills in, so "on the number line" is a request.
const WORK_SPACES: [&str; 6] = [
    "number line",
    "number lines",
    "ten frame",
    "ten frames",
    "coordinate plane",
    "coordinate grid",
];

/// Topics that are drawn when someone is told to illustrate them.
const TOPICS: [&str; 5] = ["cycle", "food chain", "process", "layers", "parts of"];

/// Verbs that make a drawing when a drawing is their object.
const MAKE: [&str; 12] = [
    "draw",
    "sketch",
    "make",
    "create",
    "construct",
    "complete",
    "plot",
    "produce",
    "build",
    "prepare",
    "design",
    "label",
];

/// Words that bring in a new drawing when it is "a graph" and not "the graph".
const WITH_NEW: [&str; 18] = [
    "include",
    "add",
    "use",
    "using",
    "show",
    "display",
    "represent",
    "present",
    "provide",
    "give",
    "submit",
    "attach",
    "with",
    "as",
    "in",
    "on",
    "need",
    "needs",
];

/// Words after "draw" that are not drawings.
const NOT_DRAWN: [&str; 34] = [
    "conclusion",
    "conclusions",
    "inference",
    "inferences",
    "comparison",
    "comparisons",
    "connection",
    "connections",
    "parallels",
    "distinction",
    "contrast",
    "attention",
    "evidence",
    "inspiration",
    "strength",
    "on",
    "upon",
    "from",
    "near",
    "breath",
    "lots",
    "card",
    "cards",
    "ace",
    "marble",
    "marbles",
    "ticket",
    "tickets",
    "name",
    "names",
    "number",
    "numbers",
    "sample",
    "samples",
];

/// Words that end the object of "draw".
const AFTER_OBJECT: [&str; 12] = [
    "of", "with", "on", "from", "to", "for", "in", "that", "and", "showing", "using", "by",
];

/// Words after "plot" or "graph" that make it a thing and not an instruction.
const THING: [&str; 20] = [
    "of",
    "theory",
    "algorithm",
    "algorithms",
    "traversal",
    "database",
    "summary",
    "twist",
    "structure",
    "development",
    "shows",
    "show",
    "below",
    "above",
    "is",
    "are",
    "was",
    "has",
    "paper",
    "and",
];

/// Words that point at a drawing that is already there.
const ALREADY_THERE: [&str; 9] = [
    "below",
    "above",
    "shown",
    "given",
    "provided",
    "attached",
    "following",
    "opposite",
    "right",
];

/// Words an instruction can follow, besides the start of a sentence.
const BEFORE_AN_ORDER: [&str; 24] = [
    "and", "then", "to", "please", "you", "must", "should", "will", "can", "also", "now", "or",
    "next", "first", "finally", "lets", "us", "students", "points", "point", "marks", "pts", "i",
    "we",
];

const DETERMINED: [&str; 7] = ["the", "this", "that", "these", "those", "each", "its"];

/// The folded sentences that ask for a drawing, or `None` when there are none.
pub(super) fn asks_for_drawing(assignment: &str) -> Option<String> {
    let whole = fold(assignment);
    let foreign = OTHER_LANGUAGES.iter().any(|w| has_phrase(&whole, w))
        || foreign_kind(&whole)
        || ["sch\u{e9}ma", "sche\u{301}ma"]
            .iter()
            .any(|w| assignment.to_lowercase().contains(w));
    if foreign {
        return Some(whole);
    }
    let asking: String = sentences(assignment)
        .iter()
        .map(|s| fold(s))
        .filter(|s| asks(s))
        .collect();
    if asking.is_empty() {
        return None;
    }
    // The kind is often named in the sentence before or after.
    Some(if kinds_named(&asking).is_empty() {
        format!("{asking}{}", drawn_things(&whole))
    } else {
        asking
    })
}

/// Names of drawings that are never just a topic, taken from the whole assignment.
fn drawn_things(whole: &str) -> String {
    let mut out = String::new();
    for (kind, phrases) in TRIGGERS {
        if matches!(kind, "cycle" | "chain" | "right_triangle") {
            continue;
        }
        for p in phrases.iter().filter(|p| has_phrase(whole, p)) {
            out.push_str(p);
            out.push(' ');
        }
    }
    out
}

/// Whether a kind is named in another language. Those names are requests in themselves.
fn foreign_kind(whole: &str) -> bool {
    FOREIGN_KINDS.iter().any(|p| has_phrase(whole, p))
}

/// Kinds named in folded text, in the order of [`TRIGGERS`].
pub(super) fn kinds_named(folded: &str) -> Vec<&'static str> {
    TRIGGERS
        .iter()
        .filter(|(kind, words)| {
            words.iter().any(|w| has_phrase(folded, w))
                || *kind == "plane" && names_an_equation(folded)
        })
        .map(|(kind, _)| *kind)
        .collect()
}

/// "plot y = 2x + 1", "graph f(x)", "plot A(1, 2)", "plot the following points".
fn names_an_equation(folded: &str) -> bool {
    let words: Vec<&str> = folded.split(' ').filter(|w| !w.is_empty()).collect();
    words.iter().enumerate().any(|(i, w)| {
        matches!(*w, "plot" | "graph" | "sketch")
            && words[i + 1..].iter().take(4).any(|n| {
                n.chars().count() == 1
                    && !matches!(*n, "a" | "i")
                    && n.chars().all(|c| c.is_ascii_lowercase())
                    || matches!(
                        *n,
                        "points"
                            | "point"
                            | "line"
                            | "lines"
                            | "equation"
                            | "equations"
                            | "function"
                            | "functions"
                            | "inequality"
                            | "inequalities"
                            | "parabola"
                            | "curve"
                            | "ordered"
                    )
                    || *w == "plot" && n.chars().all(|c| c.is_ascii_digit())
            })
    })
}

/// Splits at sentence ends, blank lines, list items and headings, but not at wrapped lines.
fn sentences(text: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    for line in text.lines() {
        let line = line.trim();
        let body = without_item_mark(line);
        if line.is_empty() || body.len() < line.len() {
            out.push(String::new());
        }
        let chars: Vec<char> = body.chars().collect();
        for (i, c) in chars.iter().enumerate() {
            let ends = matches!(c, '!' | '?' | ';' | ':')
                || *c == '.' && chars.get(i + 1).is_none_or(|n| n.is_whitespace());
            if let Some(last) = out.last_mut() {
                last.push(if *c == '\'' { '\u{300}' } else { *c });
            }
            if ends {
                out.push(String::new());
            }
        }
        if let Some(last) = out.last_mut() {
            last.push(' ');
        }
        if line.starts_with('#') {
            out.push(String::new());
        }
    }
    out.retain(|s| !s.trim().is_empty());
    out
}

/// The line without a leading `- `, `# `, `1.`, `a)` or `(b)`.
fn without_item_mark(line: &str) -> &str {
    let text = line.trim_start_matches(['#', '*', '-', '+', '>', '\u{2022}', ' ', '(']);
    let end = text
        .char_indices()
        .take(4)
        .find(|(_, c)| matches!(c, '.' | ')'));
    match end {
        Some((i, _)) if i > 0 && text[..i].chars().all(char::is_alphanumeric) => {
            text[i + 1..].trim_start()
        }
        _ => text,
    }
}

/// Whether one folded sentence asks for a drawing.
fn asks(sentence: &str) -> bool {
    let words: Vec<&str> = sentence.split(' ').filter(|w| !w.is_empty()).collect();
    let negated = |i: usize| {
        words[i.saturating_sub(2)..i]
            .iter()
            .any(|w| matches!(*w, "not" | "never" | "dont" | "without" | "no"))
    };
    let chance = [
        "probability",
        "chance",
        "random",
        "randomly",
        "replacement",
        "deck",
        "bag",
    ]
    .iter()
    .any(|w| words.contains(w));
    (0..words.len()).any(|i| !negated(i) && asks_at(&words, i, chance))
}

fn asks_at(words: &[&str], i: usize, chance: bool) -> bool {
    let word = words[i];
    let order = i == 0
        || BEFORE_AN_ORDER.contains(&words[i - 1])
        || words[i - 1].chars().all(|c| c.is_ascii_digit());
    let after = &words[i + 1..];
    let next = after.first().copied().unwrap_or("");
    let has_drawing = after
        .iter()
        .take(8)
        .enumerate()
        .any(|(k, _)| drawing_at(&after[k..]).is_some());
    match word {
        "draw" | "sketch" if order => {
            let other = NOT_DRAWN.contains(&next)
                || after
                    .iter()
                    .take(5)
                    .take_while(|w| !AFTER_OBJECT.contains(w))
                    .any(|w| NOT_DRAWN.contains(w));
            if has_drawing || !(other || chance) {
                return true;
            }
        }
        "illustrate" if order => {
            let window = after[..after.len().min(7)].join(" ");
            if has_drawing || TOPICS.iter().any(|t| has_phrase(&fold(&window), t)) {
                return true;
            }
        }
        "graph" | "plot" if order && !THING.contains(&next) => return true,
        _ => {}
    }
    let make = MAKE.contains(&word);
    if !(make || WITH_NEW.contains(&word)) {
        return false;
    }
    // The nearest drawing after the word, and how it is pointed at.
    let Some((k, len)) = (0..after.len().min(9)).find_map(|k| Some((k, drawing_at(&after[k..])?)))
    else {
        return false;
    };
    let tail = &after[(k + len).min(after.len())..];
    let there = tail.iter().take(3).any(|w| ALREADY_THERE.contains(w))
        || after[..k]
            .iter()
            .any(|w| matches!(*w, "given" | "following" | "attached"));
    let workspace = WORK_SPACES
        .iter()
        .any(|w| has_phrase(&fold(&after[k..(k + len).min(after.len())].join(" ")), w));
    let known = after[..k].iter().position(|w| DETERMINED.contains(w));
    match known {
        _ if matches!(word, "complete" | "label") => k <= 4,
        _ if there => false,
        Some(d) => (make && d <= 1) || (workspace && d == 0),
        None if make => true,
        None => {
            k <= 4 && !tail.first().is_some_and(|w| THING[1..6].contains(w)) && !graph_theory(words)
        }
    }
}

/// Words that show that "graph" means vertices and edges.
fn graph_theory(words: &[&str]) -> bool {
    [
        "vertices",
        "vertex",
        "edges",
        "bipartite",
        "planar",
        "acyclic",
        "nodes",
    ]
    .iter()
    .any(|w| words.contains(w))
}

/// How many words the drawing at the start of `words` takes, if there is one.
fn drawing_at(words: &[&str]) -> Option<usize> {
    DRAWINGS.iter().find_map(|d| {
        let name: Vec<&str> = d.split(' ').collect();
        words.starts_with(&name).then_some(name.len())
    })
}

/// Lowercases, drops accents and turns everything but letters and digits into single spaces.
fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push(' ');
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = match c {
            '\u{e0}'..='\u{e5}' => 'a',
            '\u{e7}' => 'c',
            '\u{e8}'..='\u{eb}' => 'e',
            '\u{ec}'..='\u{ef}' => 'i',
            '\u{f1}' => 'n',
            '\u{f2}'..='\u{f6}' => 'o',
            '\u{f9}'..='\u{fc}' => 'u',
            // Combining accents after a plain letter.
            '\u{300}'..='\u{36f}' => continue,
            c => c,
        };
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    if !out.ends_with(' ') {
        out.push(' ');
    }
    out
}

fn has_phrase(folded: &str, phrase: &str) -> bool {
    if phrase.is_ascii() {
        folded.contains(&format!(" {phrase} "))
    } else {
        // Scripts without spaces.
        folded.contains(phrase)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_follow_lists_and_wrapped_lines() {
        let found =
            sentences("# Lab\n1. Solve for x.\n2. Make a\nbar graph. Use 2.5 cm!\n\n(b) End");
        let plain: Vec<&str> = found.iter().map(|s| s.trim()).collect();
        assert_eq!(
            plain,
            [
                "Lab",
                "Solve for x.",
                "Make a bar graph.",
                "Use 2.5 cm!",
                "End"
            ]
        );
    }

    #[test]
    fn every_kind_list_names_a_real_kind() {
        for (kind, _) in TRIGGERS {
            assert!(super::super::example(kind).is_some(), "{kind}");
        }
    }
}
