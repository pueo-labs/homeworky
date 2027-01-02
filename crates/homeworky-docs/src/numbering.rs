//! Works out the numbers that Word and `LibreOffice` print in front of automatic list items.
//!
//! The text of an automatic list does not hold its numbers. They come from the list definitions
//! (`numbering.xml` and `styles.xml` in Word, list styles in ODF) and from the items before it.

use std::collections::{HashMap, HashSet};

use quick_xml::Reader;
use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};

/// Levels in one list. Word has nine and ODF has ten.
const LEVELS: usize = 10;
/// Longest pattern such as `(%1)` that is kept, in characters.
const MAX_PATTERN: usize = 40;
/// Longest printed label, in characters.
const MAX_LABEL: usize = 40;
/// Highest number that is counted.
const MAX_NUMBER: u32 = 1_000_000;
/// Styles followed from one to the style it is based on.
const MAX_STYLE_CHAIN: usize = 20;

pub(crate) fn local_name(raw: &str) -> &str {
    raw.rsplit(':').next().unwrap_or(raw)
}

/// Value of the attribute with this local name.
pub(crate) fn attribute(e: &BytesStart<'_>, name: &str) -> Option<String> {
    e.attributes().flatten().find_map(|attr| {
        (local_name(attr.key.as_ref()) == name)
            .then(|| attr.normalized_value(XmlVersion::default()).ok())
            .flatten()
            .map(std::borrow::Cow::into_owned)
    })
}

/// Calls `start` for every element and `end` for every closed one. Stops at malformed XML.
fn walk(xml: &[u8], mut start: impl FnMut(&str, &BytesStart<'_>), mut end: impl FnMut(&str)) {
    let mut reader = Reader::from_reader(xml);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => start(local_name(e.name().as_ref()), e),
            Ok(Event::Empty(ref e)) => {
                start(local_name(e.name().as_ref()), e);
                end(local_name(e.name().as_ref()));
            }
            Ok(Event::End(ref e)) => end(local_name(e.name().as_ref())),
            Ok(Event::Eof) | Err(_) => return,
            Ok(_) => {}
        }
        buf.clear();
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Format {
    #[default]
    Decimal,
    /// `01`, `02`.
    Padded,
    Lower,
    Upper,
    LowerRoman,
    UpperRoman,
    /// A bullet, or a level without a number.
    Nothing,
}

impl Format {
    fn from_word(name: &str) -> Self {
        match name {
            "decimalZero" => Self::Padded,
            "lowerLetter" => Self::Lower,
            "upperLetter" => Self::Upper,
            "lowerRoman" => Self::LowerRoman,
            "upperRoman" => Self::UpperRoman,
            "bullet" | "none" => Self::Nothing,
            _ => Self::Decimal,
        }
    }

    fn from_odf(name: &str) -> Self {
        match name {
            "" => Self::Nothing,
            "a" => Self::Lower,
            "A" => Self::Upper,
            "i" => Self::LowerRoman,
            "I" => Self::UpperRoman,
            _ => Self::Decimal,
        }
    }

    fn print(self, n: u32) -> String {
        match self {
            Self::Nothing => String::new(),
            Self::Padded => format!("{n:02}"),
            Self::Lower | Self::Upper if (1..=26 * 9).contains(&n) => {
                let first = if self == Self::Lower { b'a' } else { b'A' };
                let letter = char::from(first + u8::try_from((n - 1) % 26).unwrap_or(0));
                // Word goes on with `aa`, `bb` after `z`.
                std::iter::repeat_n(letter, (n as usize - 1) / 26 + 1).collect()
            }
            Self::UpperRoman if (1..4_000).contains(&n) => roman(n),
            Self::LowerRoman if (1..4_000).contains(&n) => roman(n).to_lowercase(),
            _ => n.to_string(),
        }
    }
}

fn roman(mut n: u32) -> String {
    const SIGNS: [(u32, &str); 13] = [
        (1_000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for (value, sign) in SIGNS {
        while n >= value {
            out.push_str(sign);
            n -= value;
        }
    }
    out
}

/// How one level of a list prints its number.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Level {
    format: Format,
    /// `%1.` or `(%2)`, where the digit names a level.
    pattern: String,
    start: u32,
    /// Counts on when an outer level moves on.
    keeps_counting: bool,
    /// Prints the numbers of outer levels as plain digits.
    all_digits: bool,
}

impl Default for Level {
    fn default() -> Self {
        Self {
            format: Format::Nothing,
            pattern: String::new(),
            start: 1,
            keeps_counting: false,
            all_digits: false,
        }
    }
}

type Levels = [Level; LEVELS];

fn number(text: &str) -> u32 {
    text.trim().parse::<u32>().unwrap_or(1).min(MAX_NUMBER)
}

fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// How far one list has counted at each level.
#[derive(Clone, Copy, Debug, Default)]
struct Count([Option<u32>; LEVELS]);

impl Count {
    /// Counts one more item at `level`, or starts at `start`, and returns its label.
    fn next(&mut self, levels: &Levels, level: usize, start: Option<u32>) -> String {
        let own = &levels[level];
        self.0[level] = Some(match (start, self.0[level]) {
            (Some(start), _) => start,
            (None, Some(n)) => n.saturating_add(1).min(MAX_NUMBER),
            (None, None) => own.start,
        });
        for (deeper, count) in self.0.iter_mut().enumerate().skip(level + 1) {
            if !levels[deeper].keeps_counting {
                *count = None;
            }
        }
        if own.format == Format::Nothing {
            return String::new();
        }
        let mut label = String::new();
        let mut chars = own.pattern.chars().peekable();
        while let Some(c) = chars.next() {
            let named = chars
                .peek()
                .and_then(|d| d.to_digit(10))
                .and_then(|d| (d as usize).checked_sub(1))
                .filter(|_| c == '%');
            let Some(named) = named else {
                label.push(c);
                continue;
            };
            chars.next();
            let shown = &levels[named];
            let value = self.0[named].unwrap_or(shown.start);
            let format = if own.all_digits {
                Format::Decimal
            } else {
                shown.format
            };
            label.push_str(&format.print(value));
        }
        clip(label.trim(), MAX_LABEL)
    }
}

/// Puts a list label in front of the text of its item. Items of inner levels are indented.
pub(crate) fn labelled(label: &str, level: usize, text: &str) -> String {
    if label.is_empty() {
        return text.to_owned();
    }
    // `1` and a word look like one sentence. The tab shows that the number is a label.
    let gap = if label.ends_with(|c: char| c.is_alphanumeric()) {
        "\t"
    } else {
        " "
    };
    let line = format!("{}{label}{gap}{text}", "   ".repeat(level));
    line.trim_end().to_owned()
}

#[derive(Debug, Default)]
struct WordStyle {
    based_on: Option<String>,
    list: Option<String>,
    level: Option<usize>,
}

/// A `w:num`: a list that uses a definition, with its own changes.
#[derive(Debug, Default)]
struct WordList {
    definition: String,
    starts: HashMap<usize, u32>,
}

/// Automatic numbers of a Word document.
#[derive(Debug, Default)]
pub(crate) struct WordNumbers {
    definitions: HashMap<String, Levels>,
    /// Definitions that take their levels from the list of a style.
    links: HashMap<String, String>,
    /// Level of a definition that belongs to a paragraph style.
    style_levels: HashMap<(String, String), usize>,
    lists: HashMap<String, WordList>,
    styles: HashMap<String, WordStyle>,
    default_style: Option<String>,
    counts: HashMap<String, Count>,
    started: HashSet<(String, usize)>,
}

/// List settings found in the properties of one Word paragraph.
#[derive(Debug, Default)]
pub(crate) struct WordItem {
    pub style: Option<String>,
    pub list: Option<String>,
    pub level: Option<usize>,
    /// Inside the properties that a tracked change replaced.
    pub in_old_properties: bool,
}

fn level_index(text: &str) -> Option<usize> {
    text.trim().parse().ok().filter(|level| *level < LEVELS)
}

impl WordNumbers {
    /// Reads `word/numbering.xml` and `word/styles.xml`. What cannot be read has no numbers.
    pub fn read(numbering: &[u8], styles: &[u8]) -> Self {
        let mut all = Self::default();
        all.read_numbering(numbering);
        all.read_styles(styles);
        all
    }

    fn read_numbering(&mut self, xml: &[u8]) {
        let mut definition: Option<String> = None;
        let mut list: Option<String> = None;
        let mut level: Option<usize> = None;
        walk(
            xml,
            |name, e| {
                let value = || attribute(e, "val").unwrap_or_default();
                match name {
                    "abstractNum" => {
                        definition = attribute(e, "abstractNumId");
                        list = None;
                    }
                    "num" => {
                        list = attribute(e, "numId");
                        definition = None;
                    }
                    "abstractNumId" => {
                        if let Some(list) = &list {
                            self.lists.entry(list.clone()).or_default().definition = value();
                        }
                    }
                    "numStyleLink" => {
                        if let Some(definition) = &definition {
                            self.links.insert(definition.clone(), value());
                        }
                    }
                    "lvl" | "lvlOverride" => {
                        level = attribute(e, "ilvl").as_deref().and_then(level_index);
                    }
                    "startOverride" => {
                        if let (Some(list), Some(level)) = (&list, level) {
                            self.lists
                                .entry(list.clone())
                                .or_default()
                                .starts
                                .insert(level, number(&value()));
                        }
                    }
                    "start" | "numFmt" | "lvlText" | "lvlRestart" | "isLgl" | "pStyle" => {
                        let (Some(definition), Some(index)) = (&definition, level) else {
                            return;
                        };
                        if name == "pStyle" {
                            self.style_levels
                                .insert((definition.clone(), value()), index);
                            return;
                        }
                        let levels = self.definitions.entry(definition.clone()).or_default();
                        let own = &mut levels[index];
                        match name {
                            "start" => own.start = number(&value()),
                            "numFmt" => own.format = Format::from_word(&value()),
                            "lvlText" => own.pattern = clip(&value(), MAX_PATTERN),
                            "lvlRestart" => own.keeps_counting = value() == "0",
                            _ => own.all_digits = !matches!(value().as_str(), "0" | "false"),
                        }
                    }
                    _ => {}
                }
            },
            |_| {},
        );
    }

    fn read_styles(&mut self, xml: &[u8]) {
        let mut id: Option<String> = None;
        walk(
            xml,
            |name, e| {
                if name == "style" {
                    id = attribute(e, "styleId");
                    if attribute(e, "type").as_deref() == Some("paragraph")
                        && attribute(e, "default").is_some_and(|d| d == "1" || d == "true")
                    {
                        self.default_style.clone_from(&id);
                    }
                    return;
                }
                let Some(id) = id.as_ref() else { return };
                let value = || attribute(e, "val").unwrap_or_default();
                match name {
                    "basedOn" => {
                        self.styles.entry(id.clone()).or_default().based_on = Some(value());
                    }
                    "numId" => self.styles.entry(id.clone()).or_default().list = Some(value()),
                    "ilvl" => {
                        self.styles.entry(id.clone()).or_default().level = level_index(&value());
                    }
                    _ => {}
                }
            },
            |_| {},
        );
    }

    /// The list and level that a style gives to its paragraphs.
    fn list_of_style(&self, style: &str) -> Option<(String, usize)> {
        let mut name = style;
        let mut level = None;
        for _ in 0..MAX_STYLE_CHAIN {
            let found = self.styles.get(name)?;
            level = level.or(found.level);
            if let Some(list) = &found.list {
                let definition = &self.lists.get(list)?.definition;
                let named = self
                    .style_levels
                    .get(&(definition.clone(), name.to_owned()))
                    .copied();
                return Some((list.clone(), level.or(named).unwrap_or(0)));
            }
            name = found.based_on.as_deref()?;
        }
        None
    }

    /// Counts the paragraph and returns its label and level, when it has a number on the page.
    pub fn next(&mut self, item: &WordItem) -> Option<(String, usize)> {
        let style = item.style.as_ref().or(self.default_style.as_ref());
        let styled = style.and_then(|style| self.list_of_style(style));
        let (list, level) = match (&item.list, styled) {
            (Some(list), styled) => (
                list.clone(),
                item.level
                    .or(styled.map(|(_, level)| level))
                    .unwrap_or_default(),
            ),
            (None, Some((list, level))) => (list, item.level.unwrap_or(level)),
            (None, None) => return None,
        };
        // `0` takes the paragraph out of its list.
        let own = self.lists.get(&list)?;
        let mut definition = own.definition.clone();
        if let Some(style) = self.links.get(&definition)
            && let Some((linked, _)) = self.list_of_style(style)
            && let Some(linked) = self.lists.get(&linked)
        {
            definition.clone_from(&linked.definition);
        }
        let levels = self
            .definitions
            .get(&definition)
            .filter(|_| level < LEVELS)?;
        let start = own.starts.get(&level).copied();
        let start = start.filter(|_| self.started.insert((list, level)));
        let label = self
            .counts
            .entry(definition)
            .or_default()
            .next(levels, level, start);
        (!label.is_empty()).then_some((label, level))
    }
}

/// Name of the style that numbers headings in ODF.
const OUTLINE: &str = "\u{0}outline";

/// One open `text:list`.
#[derive(Debug)]
struct OpenList {
    style: String,
    /// Index of the count it uses.
    count: usize,
    /// Goes on with an earlier list.
    goes_on: bool,
    item: Option<OpenItem>,
}

#[derive(Debug, Default)]
struct OpenItem {
    start: Option<u32>,
    /// The number was printed, or the item has none.
    done: bool,
    /// A paragraph of this item was read.
    has_text: bool,
}

/// Automatic numbers of an `OpenDocument` text.
#[derive(Debug, Default)]
pub(crate) struct OdfNumbers {
    styles: HashMap<String, Levels>,
    /// List style that a paragraph style asks for.
    paragraph_styles: HashMap<String, String>,
    counts: Vec<Count>,
    by_id: HashMap<String, usize>,
    by_style: HashMap<String, usize>,
    open: Vec<OpenList>,
    outline: Count,
}

impl OdfNumbers {
    /// Reads the list styles of `styles.xml` and `content.xml`.
    pub fn read(styles: &[u8], content: &[u8]) -> Self {
        let mut all = Self::default();
        all.read_styles(styles);
        all.read_styles(content);
        all
    }

    fn read_styles(&mut self, xml: &[u8]) {
        let mut style: Option<String> = None;
        walk(
            xml,
            |name, e| match name {
                "list-style" => style = attribute(e, "name"),
                "outline-style" => style = Some(OUTLINE.to_owned()),
                "style" => {
                    if let (Some(name), Some(list)) =
                        (attribute(e, "name"), attribute(e, "list-style-name"))
                    {
                        self.paragraph_styles.insert(name, list);
                    }
                }
                "list-level-style-number" | "outline-level-style" => {
                    let index = attribute(e, "level")
                        .and_then(|level| level.trim().parse::<usize>().ok())
                        .and_then(|level| level.checked_sub(1))
                        .filter(|index| *index < LEVELS);
                    if let (Some(style), Some(index)) = (&style, index) {
                        self.styles.entry(style.clone()).or_default()[index] = odf_level(e, index);
                    }
                }
                _ => {}
            },
            |_| {},
        );
    }

    pub fn open_list(&mut self, e: &BytesStart<'_>) {
        // Deeper lists than a document can have would only cost memory.
        let style = attribute(e, "style-name")
            .or_else(|| self.open.last().map(|outer| outer.style.clone()))
            .unwrap_or_default();
        let asks = attribute(e, "continue-numbering").is_some_and(|v| v == "true");
        let level = self.open.len();
        let (count, goes_on) = if let Some(outer) = self.open.last() {
            let inherits = outer.goes_on && outer.item.as_ref().is_some_and(|item| !item.has_text);
            (outer.count, asks || inherits)
        } else {
            let earlier = attribute(e, "continue-list")
                .and_then(|id| self.by_id.get(&id).copied())
                .or_else(|| self.by_style.get(&style).copied().filter(|_| asks));
            let count = earlier.unwrap_or_else(|| {
                self.counts.push(Count::default());
                self.counts.len() - 1
            });
            (count, earlier.is_some())
        };
        if !goes_on && let Some(count) = self.counts.get_mut(count) {
            for counted in count.0.iter_mut().skip(level) {
                *counted = None;
            }
        }
        if level == 0 {
            self.by_style.insert(style.clone(), count);
            if let Some(id) = attribute(e, "id") {
                self.by_id.insert(id, count);
            }
        }
        self.open.push(OpenList {
            style,
            count,
            goes_on,
            item: None,
        });
    }

    pub fn close_list(&mut self) {
        self.open.pop();
    }

    /// Starts a `text:list-item`, or a `text:list-header`, which has no number.
    pub fn open_item(&mut self, e: &BytesStart<'_>, numbered: bool) {
        if let Some(list) = self.open.last_mut() {
            list.item = Some(OpenItem {
                start: attribute(e, "start-value").map(|v| number(&v)),
                done: !numbered,
                has_text: false,
            });
        }
    }

    /// Counts a paragraph or heading and returns its label and level, when it has a number.
    pub fn next(&mut self, e: &BytesStart<'_>) -> Option<(String, usize)> {
        let level = self.open.len().checked_sub(1);
        let Some(level) = level else {
            return self.next_heading(e);
        };
        for list in &mut self.open {
            if let Some(item) = &mut list.item {
                item.has_text = true;
            }
        }
        let list = self.open.last_mut()?;
        let item = list.item.as_mut().filter(|item| !item.done)?;
        item.done = true;
        let start = item.start;
        let asked = attribute(e, "style-name").and_then(|name| self.paragraph_styles.get(&name));
        let levels = self
            .styles
            .get(&list.style)
            .or_else(|| self.styles.get(asked?))?;
        if level >= LEVELS {
            return None;
        }
        let label = self.counts.get_mut(list.count)?.next(levels, level, start);
        (!label.is_empty()).then_some((label, level))
    }

    fn next_heading(&mut self, e: &BytesStart<'_>) -> Option<(String, usize)> {
        if local_name(e.name().as_ref()) != "h"
            || attribute(e, "is-list-header").is_some_and(|v| v == "true")
        {
            return None;
        }
        let level = attribute(e, "outline-level")
            .and_then(|level| level.trim().parse::<usize>().ok())
            .and_then(|level| level.checked_sub(1))
            .filter(|level| *level < LEVELS)?;
        let label = self.outline.next(self.styles.get(OUTLINE)?, level, None);
        // A heading is not an item of an inner list, so it is not indented.
        (!label.is_empty()).then_some((label, 0))
    }
}

fn odf_level(e: &BytesStart<'_>, index: usize) -> Level {
    let text = |name| clip(&attribute(e, name).unwrap_or_default(), MAX_PATTERN);
    let shown = attribute(e, "display-levels")
        .and_then(|levels| levels.trim().parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, index + 1);
    let names: Vec<String> = (index + 1 - shown..=index)
        .map(|level| format!("%{}", level + 1))
        .collect();
    Level {
        format: Format::from_odf(&text("num-format")),
        pattern: format!(
            "{}{}{}",
            text("num-prefix"),
            names.join("."),
            text("num-suffix")
        ),
        start: attribute(e, "start-value").map_or(1, |v| number(&v)),
        ..Level::default()
    }
}
