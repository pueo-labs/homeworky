//! Decides which answer belongs to which question, field or choice.
//!
//! Everything here prefers "not sure" over a guess: an answer in the wrong place is worse than
//! one on an answer page.

/// Lowercase text without spaces or blank lines, for comparing a question with its copy.
pub(super) fn compact(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '_' | '\u{2026}'))
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201C}' | '\u{201D}' => '"',
            c => c,
        })
        .collect()
}

/// Whether two compacted question texts are the same question, allowing one to be cut short.
pub(super) fn same_question(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    short == long || (short.chars().count() >= 4 && long.starts_with(short))
}

/// Reads a question number at the start of a line: `3.`, `3)`, `(3)`, `Question 3:`, `Q3`.
/// Returns the number and the byte offset of the question text.
pub(super) fn question_label(line: &str) -> Option<(u32, usize)> {
    let lower = line.to_ascii_lowercase();
    let mut at = lower.len() - lower.trim_start().len();
    let mut worded = false;
    for word in ["question", "problem", "exercise", "task", "no.", "q", "#"] {
        if lower[at..].starts_with(word) {
            at += word.len();
            at += lower[at..].len() - lower[at..].trim_start().len();
            worded = true;
            break;
        }
    }
    let open = lower[at..].starts_with('(');
    at += usize::from(open);
    let digits = lower[at..].bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 3 {
        return None;
    }
    let number = lower[at..at + digits].parse().ok()?;
    at += digits;
    let rest = &lower[at..];
    let mark = rest.chars().next();
    match mark {
        Some(')') => at += 1,
        Some('.' | ':') if !open && !rest[1..].starts_with(|c: char| c.is_ascii_digit()) => at += 1,
        None if worded && !open => {}
        Some(c) if worded && !open && c.is_whitespace() => {}
        _ => return None,
    }
    at += line[at..].len() - line[at..].trim_start().len();
    Some((number, at))
}

/// The question number in a field name such as `q3`, `Answer_3`, `form1.Question 3` or `3`.
/// Names like `Text3` say nothing about the question, so they give `None`.
pub(super) fn number_in_name(name: &str) -> Option<u32> {
    const WORDS: [&str; 14] = [
        "q", "question", "a", "ans", "answer", "problem", "prob", "item", "task", "t", "no", "num",
        "number", "response",
    ];
    let mut plain = name.to_lowercase();
    while let Some(open) = plain.find('[') {
        let Some(len) = plain[open..].find(']') else {
            break;
        };
        plain.replace_range(open..=open + len, "");
    }
    plain.rsplit('.').find_map(|segment| {
        let mut number = None;
        let mut rest = segment;
        while let Some(first) = rest.chars().next() {
            let len = if first.is_ascii_digit() {
                let len = rest.bytes().take_while(u8::is_ascii_digit).count();
                if number.is_some() || len > 3 {
                    return None;
                }
                number = rest[..len].parse().ok();
                len
            } else if first.is_alphabetic() {
                let len = rest
                    .find(|c: char| !c.is_alphabetic())
                    .unwrap_or(rest.len());
                if !WORDS.contains(&&rest[..len]) {
                    return None;
                }
                len
            } else {
                first.len_utf8()
            };
            rest = &rest[len..];
        }
        number
    })
}

/// A header line every worksheet has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Header {
    Name,
    Date,
}

/// Recognizes a label or field name that asks for the student's name or the date.
pub(super) fn header_label(text: &str) -> Option<Header> {
    let last = text.rsplit('.').find(|s| !s.trim().is_empty())?;
    let plain: String = last
        .chars()
        .filter(|c| c.is_alphabetic())
        .flat_map(char::to_lowercase)
        .collect();
    match plain.as_str() {
        "name" | "studentname" | "yourname" | "enteryourname" | "myname" | "fullname"
        | "student" | "studentsname" | "nameofstudent" | "nombre" | "nom" => Some(Header::Name),
        "date" | "todaysdate" | "fecha" | "datum" | "enterdate" | "enterthedate" => {
            Some(Header::Date)
        }
        _ => None,
    }
}

/// Turns a drafted answer into the plain text a person would write on the sheet: no Markdown
/// marks, no repeated question number and no repeated question.
pub(super) fn clean_answer(answer: &str, prompt: &str, number: usize) -> String {
    let split = if answer.trim_start().starts_with('|') {
        answer.to_owned()
    } else {
        answer.replace(" | ", "\n")
    };
    let mut lines: Vec<String> = split
        .lines()
        .map(|line| {
            line.trim()
                .trim_start_matches('#')
                .replace("**", "")
                .replace('`', "")
                .trim()
                .to_owned()
        })
        .filter(|line| !line.is_empty())
        .collect();
    if let Some(first) = lines.first_mut() {
        if let Some((n, at)) = question_label(first)
            && usize::try_from(n) == Ok(number)
            && at < first.len()
        {
            first.replace_range(..at, "");
        }
        let question = prompt.lines().next().unwrap_or_default();
        let question = question.split("__").next().unwrap_or_default();
        if let Some(rest) = after_repeated(first, question) {
            *first = rest;
        }
        for label in ["answer:", "ans:"] {
            if first.len() > label.len()
                && first.is_char_boundary(label.len())
                && first[..label.len()].eq_ignore_ascii_case(label)
            {
                *first = first[label.len()..].trim().to_owned();
            }
        }
    }
    lines.retain(|l| !l.is_empty());
    lines.join("\n")
}

/// The rest of `line` when it starts by repeating `question`, ignoring spacing and case.
fn after_repeated(line: &str, question: &str) -> Option<String> {
    let wanted = compact(question);
    if wanted.chars().count() < 2 {
        return None;
    }
    let mut left = wanted.as_str();
    for (at, ch) in line.char_indices() {
        if left.is_empty() {
            let rest = line[at..].trim_start_matches([' ', '_', ':']).trim();
            let whole_word = !(ch.is_alphanumeric() && wanted.ends_with(char::is_alphanumeric));
            return (whole_word && !rest.is_empty()).then(|| rest.to_owned());
        }
        left = left.strip_prefix(compact(&ch.to_string()).as_str())?;
    }
    None
}

/// Splits an answer into exactly `count` parts, or gives up.
pub(super) fn split_parts(answer: &str, count: usize) -> Option<Vec<String>> {
    if count == 1 {
        return Some(vec![answer.to_owned()]);
    }
    ['\n', ';', ',']
        .iter()
        .map(|sep| {
            answer
                .split(*sep)
                .map(|part| strip_letter(part).1.trim().to_owned())
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
        })
        .find(|parts| parts.len() == count)
}

/// Splits a choice label off `text`: `B) Paris` gives `b` and `Paris`.
fn strip_letter(text: &str) -> (Option<char>, &str) {
    let text = text.trim();
    let inner = text.strip_prefix('(').unwrap_or(text);
    let mut chars = inner.chars();
    if let (Some(letter), Some(mark)) = (chars.next(), chars.next())
        && letter.is_ascii_alphabetic()
        && (mark == ')' || (inner.len() == text.len() && matches!(mark, '.' | ':')))
        && chars
            .as_str()
            .chars()
            .next()
            .is_none_or(char::is_whitespace)
    {
        return (Some(letter.to_ascii_lowercase()), chars.as_str().trim());
    }
    (None, text)
}

fn plain(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .trim_matches(|c: char| matches!(c, '.' | '!' | ',' | ';' | ':' | '"' | '\''))
        .to_owned()
}

/// A choice found for an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Match {
    pub(super) index: usize,
    /// The answer says more than the choice, such as a reason.
    pub(super) has_more: bool,
}

/// Finds the one option that `answer` names. Each option lists every text known for it.
pub(super) fn match_option(answer: &str, options: &[Vec<String>]) -> Option<Match> {
    let only = |test: &dyn Fn(&str) -> bool| -> Option<usize> {
        let mut hits = options
            .iter()
            .enumerate()
            .filter(|(_, texts)| texts.iter().any(|t| !t.trim().is_empty() && test(t)))
            .map(|(i, _)| i);
        let first = hits.next()?;
        hits.next().is_none().then_some(first)
    };
    let exact = |index| {
        Some(Match {
            index,
            has_more: false,
        })
    };
    let whole = plain(answer);
    if whole.is_empty() {
        return None;
    }
    if let Some(index) = only(&|t| plain(t) == whole || plain(strip_letter(t).1) == whole) {
        return exact(index);
    }
    let (mut letter, rest) = strip_letter(answer);
    if letter.is_none() && whole.chars().count() == 1 {
        letter = whole.chars().next().filter(char::is_ascii_alphabetic);
    }
    if let Some(letter) = letter {
        let by_letter = only(&|t| {
            strip_letter(t).0 == Some(letter) || plain(t).chars().eq(std::iter::once(letter))
        });
        let index = by_letter.or_else(|| {
            // T and F for True and False.
            matches!(letter, 't' | 'f')
                .then(|| only(&|t| plain(t) == if letter == 't' { "true" } else { "false" }))
                .flatten()
        })?;
        let rest = plain(rest);
        let same = rest.is_empty()
            || rest.chars().eq(std::iter::once(letter))
            || options[index]
                .iter()
                .any(|t| plain(strip_letter(t).1) == rest);
        return Some(Match {
            index,
            has_more: !same,
        });
    }
    only(&|t| {
        let t = plain(strip_letter(t).1);
        !t.is_empty()
            && whole
                .strip_prefix(t.as_str())
                .and_then(|rest| rest.chars().next())
                .is_some_and(|next| matches!(next, '.' | ',' | ';' | ':' | '(' | '-'))
    })
    .map(|index| Match {
        index,
        has_more: true,
    })
}

/// Reads a yes or no answer for a single checkbox.
pub(super) fn yes_or_no(answer: &str) -> Option<bool> {
    match plain(answer).as_str() {
        "yes" | "true" | "x" | "checked" | "check" | "\u{2713}" | "\u{2714}" | "\u{2611}" => {
            Some(true)
        }
        "no" | "false" | "unchecked" | "\u{2610}" => Some(false),
        _ => None,
    }
}

/// Finds every option named in a "check all that apply" answer. All parts must match.
pub(super) fn match_several(answer: &str, options: &[Vec<String>]) -> Option<Vec<usize>> {
    if let Some(found) = match_option(answer, options)
        && !found.has_more
    {
        return Some(vec![found.index]);
    }
    for separators in [&['\n'][..], &['\n', ';'], &['\n', ';', ',']] {
        let parts: Vec<String> = answer
            .replace(" and ", ",")
            .split(separators)
            .map(|p| p.trim().trim_start_matches("- ").to_owned())
            .filter(|p| !p.is_empty())
            .collect();
        let found: Option<Vec<usize>> = parts
            .iter()
            .map(|part| {
                match_option(part, options)
                    .filter(|m| !m.has_more)
                    .map(|m| m.index)
            })
            .collect();
        if let Some(found) = found.filter(|f| !f.is_empty()) {
            return Some(found);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{
        Header, Match, clean_answer, header_label, match_option, match_several, number_in_name,
        question_label, split_parts, yes_or_no,
    };

    fn options(labels: &[&str]) -> Vec<Vec<String>> {
        labels.iter().map(|l| vec![(*l).to_owned()]).collect()
    }

    #[test]
    fn question_labels() {
        assert_eq!(question_label("3. Add"), Some((3, 3)));
        assert_eq!(question_label("  (12) Add"), Some((12, 7)));
        assert_eq!(question_label("Question 4: Why?"), Some((4, 12)));
        assert_eq!(question_label("Q7 Why?"), Some((7, 3)));
        assert_eq!(question_label("3.5 cm of rain"), None);
        assert_eq!(question_label("2026 was wet"), None);
        assert_eq!(question_label("7 + 3 = 10"), None);
        assert_eq!(question_label("Élan 3."), None);
    }

    #[test]
    fn field_names() {
        assert_eq!(number_in_name("q3"), Some(3));
        assert_eq!(number_in_name("form1[0].page1[0].Question_12[0]"), Some(12));
        assert_eq!(number_in_name("3"), Some(3));
        assert_eq!(number_in_name("Text3"), None);
        assert_eq!(number_in_name("q3_4"), None);
        assert_eq!(header_label("page1.Student_Name"), Some(Header::Name));
        assert_eq!(header_label("Date:"), Some(Header::Date));
        assert_eq!(header_label("Teacher Name"), None);
        assert_eq!(header_label("date_of_birth"), None);
    }

    #[test]
    fn answers_lose_markup_and_repetition_only() {
        assert_eq!(clean_answer("1. **7**", "3 + 4 = ____", 1), "7");
        assert_eq!(clean_answer("3 + 4 = 7", "3 + 4 = ____", 1), "7");
        assert_eq!(clean_answer("**Answer:** x = 4", "Solve", 2), "x = 4");
        assert_eq!(clean_answer("one | two", "List", 1), "one\ntwo");
        assert_eq!(clean_answer("3.5 cm", "How long?", 3), "3.5 cm");
        assert_eq!(clean_answer("2. dogs", "How many?", 5), "2. dogs");
    }

    #[test]
    fn choices_match_by_letter_or_text_but_never_by_guess() {
        let paris = options(&["A) Rome", "B) Paris", "C) Oslo"]);
        let hit = |index, has_more| Some(Match { index, has_more });
        assert_eq!(match_option("B", &paris), hit(1, false));
        assert_eq!(match_option("b) Paris", &paris), hit(1, false));
        assert_eq!(match_option("paris.", &paris), hit(1, false));
        assert_eq!(
            match_option("Paris, because of the tower", &paris),
            hit(1, true)
        );
        assert_eq!(match_option("Not Paris", &paris), None);
        assert_eq!(match_option("D", &paris), None);
        assert_eq!(
            match_option("T", &options(&["True", "False"])),
            hit(0, false)
        );
        assert_eq!(match_option("x", &options(&["x", "X"])), None);
    }

    #[test]
    fn several_choices_need_every_part() {
        let animals = options(&["Cat", "Rock", "Tree"]);
        assert_eq!(match_several("Cat and Tree", &animals), Some(vec![0, 2]));
        assert_eq!(match_several("Cat, Cloud", &animals), None);
        assert_eq!(yes_or_no("Yes"), Some(true));
        assert_eq!(yes_or_no("maybe"), None);
    }

    #[test]
    fn parts_must_match_the_number_of_blanks() {
        assert_eq!(
            split_parts("a) 4; b) 5", 2),
            Some(vec!["4".into(), "5".into()])
        );
        assert_eq!(split_parts("6, 9", 2), Some(vec!["6".into(), "9".into()]));
        assert_eq!(split_parts("6, 9", 3), None);
    }
}
