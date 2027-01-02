//! What a local model writes is compared with the page before anyone sees it.

use homeworky::early::{
    Card, Checked, Choice, Help, Stand, Task, Way, Worksheet, decided, help_request, is_useful,
    proposed, read_worksheet,
};

const NOUNS: &str = "Write N if the word is a noun. Write V if the word is a verb.

1. run ___
2. dog ___
";

/// One question as the model writes it.
fn entry(id: &str, source: &str, ask: &str, way: &str, choices: &[&str], needs: &str) -> String {
    let choices: Vec<String> = choices.iter().map(|c| format!("{c:?}")).collect();
    format!(
        "{{\"id\":{id:?},\"source\":{source:?},\"ask\":{ask:?},\"way\":{way:?},\"choices\":[{}],\"needs\":{needs:?}}}",
        choices.join(",")
    )
}

fn helped(text: &str, entries: &[String]) -> Worksheet {
    let reply = format!("{{\"questions\":[{}]}}", entries.join(","));
    let checked = Checked {
        help: Some(Help::new(text, &reply)),
        ..Checked::default()
    };
    proposed(text, &checked)
}

/// The first question of `text` when the model writes this about it.
fn first(text: &str, source: &str, ask: &str, way: &str, choices: &[&str], needs: &str) -> Card {
    helped(text, &[entry("1", source, ask, way, choices, needs)])
        .cards
        .swap_remove(0)
}

#[test]
fn a_question_with_all_its_words_is_offered_and_never_ready() {
    let ask = "Tap N if run is a noun. Tap V if run is a verb.";
    let card = first(NOUNS, "run ___", ask, "one", &["N", "V"], "nothing");
    assert_eq!((card.stand, card.show.as_str()), (Stand::Check, ask));
    assert_eq!((card.id.as_str(), card.source.as_str()), ("1", "run ___"));
    assert!(card.above.contains("noun"));
    let sheet = helped(
        NOUNS,
        &[entry("1", "run ___", ask, "one", &["N", "V"], "nothing")],
    );
    assert_eq!(sheet.for_child().count(), 0);
    // The length of a gap is nothing that a model keeps.
    let card = first(NOUNS, "run  ________", ask, "one", &["N", "V"], "nothing");
    assert_eq!(card.stand, Stand::Check);
    assert!(matches!(sheet.cards[1].stand, Stand::Kept(_)), "the other");
}

#[test]
fn what_the_page_does_not_say_is_not_used() {
    let own = read_worksheet(NOUNS).cards.swap_remove(0);
    let good = "Tap N if run is a noun. Tap V if run is a verb.";
    for (source, ask, way, choices) in [
        // Another source, a part of it, or none.
        ("jump ___", good, "one", &["N", "V"][..]),
        ("", good, "one", &["N", "V"]),
        ("ru", good, "one", &["N", "V"]),
        // A word or a number that is new, in the question or in the choices.
        (
            "run ___",
            "Tap N if quick run is a noun or V if it is a verb.",
            "one",
            &["N", "V"],
        ),
        (
            "run ___",
            "Tap N if run is a noun or V if it is a verb. 2",
            "one",
            &["N", "V"],
        ),
        ("run ___", good, "one", &["N", "V", "adjective"]),
        // The word itself is gone.
        (
            "run ___",
            "Tap N if the word is a noun. Tap V if it is a verb.",
            "one",
            &["N", "V"],
        ),
        // Choices that do not fit.
        ("run ___", good, "one", &[]),
        ("run ___", good, "one", &["N"]),
        ("run ___", good, "one", &["N", "N"]),
        ("run ___", good, "say", &["N", "V"]),
        ("run ___", "", "one", &["N", "V"]),
        ("run ___", good, "paper", &[]),
        ("run ___", good, "maybe", &["N", "V"]),
    ] {
        let card = first(NOUNS, source, ask, way, choices, "nothing");
        assert_eq!(card, own, "{source} | {ask} | {way} | {choices:?}");
    }
}

#[test]
fn numbers_and_signs_are_kept_as_they_are() {
    let text = "1. 3 dimes and 2 pennies = ___ \u{a2}\n";
    let source = "3 dimes and 2 pennies = ___ \u{a2}";
    let ask = |ask: &str| first(text, source, ask, "number", &[], "nothing");
    assert_eq!(
        ask("3 dimes and 2 pennies = ___ \u{a2}").stand,
        Stand::Check
    );
    for wrong in [
        "3 dimes and 2 pennies = ___",
        "3 dimes and pennies = ___ \u{a2}",
        "3 dimes and 20 pennies = ___ \u{a2}",
        "5 dimes and 2 pennies = ___ \u{a2}",
    ] {
        assert!(matches!(ask(wrong).stand, Stand::Kept(_)), "{wrong}");
    }
    // A number that stands there twice, and a minus, count as well.
    for (source, wrong) in [
        (
            "3 dimes + 3 dimes = ___ \u{a2}",
            "3 dimes + dimes = ___ \u{a2}",
        ),
        (
            "9 pennies - 4 pennies = ___ \u{a2}",
            "9 pennies 4 pennies = ___ \u{a2}",
        ),
    ] {
        let text = format!("1. {source}\n");
        let asked = |ask: &str| first(&text, source, ask, "number", &[], "nothing").stand;
        assert_eq!(asked(source), Stand::Check, "{source}");
        assert!(matches!(asked(wrong), Stand::Kept(_)), "{wrong}");
    }
    // Stars cannot be heard, so they must not be lost without a word.
    let stars = "1. \u{2605} \u{2605} \u{2606}\nHow many more to make 5?\n";
    let source = "\u{2605} \u{2605} \u{2606} How many more to make 5?";
    let card = first(
        stars,
        source,
        "How many more to make 5?",
        "number",
        &[],
        "nothing",
    );
    assert!(matches!(card.stand, Stand::Kept(_)), "{card:#?}");
    // And no answer is claimed for what a model wrote.
    assert_eq!(ask("3 dimes and 2 pennies = ___ \u{a2}").answer, None);
}

#[test]
fn a_question_that_was_rewritten_is_not_written_again() {
    let own = read_worksheet(NOUNS);
    let mut checked = Checked::default();
    let changed = Choice::Changed {
        text: "Can you run?".into(),
        way: Way::One,
        options: vec!["Yes".into(), "No".into()],
    };
    checked.set(&own.cards[0], Some(changed));
    let ask = "Tap N if run is a noun. Tap V if run is a verb.";
    let entry = entry("1", "run ___", ask, "one", &["N", "V"], "nothing");
    checked.help = Some(Help::new(NOUNS, &format!("{{\"questions\":[{entry}]}}")));
    let sheet = decided(&proposed(NOUNS, &checked), &checked);
    assert_eq!(sheet.cards[0].show, "Can you run?");
    assert_eq!(sheet.cards[0].stand, Stand::Ready);
}

#[test]
fn one_tap_does_not_fill_two_gaps() {
    let source = "45 = ___ tens ___ ones";
    let text = format!("1. {source}\n");
    let card = first(&text, source, source, "number", &[], "nothing");
    assert_eq!(card, read_worksheet(&text).cards[0]);
}

#[test]
fn a_direction_that_is_left_out_keeps_the_question_back() {
    let card = first(NOUNS, "run ___", "Say run.", "say", &[], "nothing");
    assert!(
        matches!(&card.stand, Stand::Kept(why) if why.contains("Write N if")),
        "{card:#?}"
    );
    // A line that is not above it, but after the last question, stays a reason too.
    let text = "1. Color words: red, blue and ___ sky\n\nNow write all of it backwards.\n";
    let source = "Color words: red, blue and ___ sky";
    let card = first(text, source, source, "say", &[], "nothing");
    assert!(matches!(card.stand, Stand::Kept(_)), "{card:#?}");
}

#[test]
fn the_model_can_hold_a_question_back_but_not_let_a_doubtful_one_go() {
    let text = "1. Do you agree?   yes   no\n2. Which pencil is the longest?   red   blue\n";
    assert_eq!(read_worksheet(text).cards[0].stand, Stand::Check);
    for (needs, said) in [
        ("picture", "picture"),
        ("question", "another question"),
        ("story", "story"),
    ] {
        let card = first(
            text,
            "Do you agree?",
            "Do you agree?",
            "one",
            &["yes", "no"],
            needs,
        );
        assert!(
            matches!(&card.stand, Stand::Kept(why) if why.contains(said)),
            "{card:#?}"
        );
        assert_eq!(card.show, "Do you agree?");
    }
    let source = "Which pencil is the longest? red blue";
    let all = [entry(
        "2",
        source,
        "Which pencil is the longest?",
        "one",
        &["red", "blue"],
        "nothing",
    )];
    let sheet = helped(text, &all);
    assert_eq!(sheet, read_worksheet(text));
}

#[test]
fn one_entry_may_hold_two_questions() {
    let text = "1. The sky is ___ and the sea is ___.\n";
    let part = |source: &str| entry("1", source, source, "say", &[], "nothing");
    let sheet = helped(text, &[part("The sky is ___"), part("and the sea is ___.")]);
    let ids: Vec<&str> = sheet.cards.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["1a", "1b"], "{sheet:#?}");
    assert!(sheet.cards.iter().all(|c| c.stand == Stand::Check));
    // Half of the words are no whole question, and no part may be used twice.
    for parts in [
        vec![part("The sky is ___")],
        vec![part("The sky is ___"), part("The sky is ___")],
    ] {
        assert_eq!(helped(text, &parts), read_worksheet(text));
    }
}

#[test]
fn a_reply_counts_for_its_own_worksheet_only() {
    let good = entry(
        "1",
        "run ___",
        "Tap N if run is a noun. Tap V if run is a verb.",
        "one",
        &["N", "V"],
        "nothing",
    );
    let help = Some(Help::new(NOUNS, &format!("{{\"questions\":[{good}]}}")));
    let checked = Checked {
        help,
        ..Checked::default()
    };
    let other = format!("{NOUNS}\nThen write all of them again.\n");
    assert_eq!(proposed(&other, &checked), read_worksheet(&other));
    for junk in [
        "",
        "{",
        "[]",
        "{\"questions\": 3}",
        "{\"questions\":[1, null, {}]}",
    ] {
        let help = Some(Help::new(NOUNS, junk));
        let checked = Checked {
            help,
            ..Checked::default()
        };
        assert_eq!(proposed(NOUNS, &checked), read_worksheet(NOUNS), "{junk}");
    }
}

#[test]
fn a_question_that_was_decided_stays_as_it_was() {
    let text = "1. Do you agree?   yes   no\n";
    let mut checked = Checked::default();
    let card = read_worksheet(text).cards.swap_remove(0);
    checked.set(&card, Some(Choice::Ask));
    let doubt = entry(
        "1",
        "Do you agree?",
        "Do you agree?",
        "one",
        &["yes", "no"],
        "picture",
    );
    checked.help = Some(Help::new(text, &format!("{{\"questions\":[{doubt}]}}")));
    let sheet = decided(&proposed(text, &checked), &checked);
    assert_eq!(sheet.for_child().count(), 1);
    assert_eq!(sheet.cards[0].mark, card.mark);
}

#[test]
fn the_model_is_asked_only_about_what_the_rules_cannot_settle() {
    let sums = read_worksheet("Spring\n\n1. 3 + 4 = ___\n");
    assert!(!is_useful(&sums));
    let text = "1. 3 + 4 = ___\n2. Sky and sea are ___ things.\n";
    let sheet = read_worksheet(text);
    assert!(is_useful(&sheet));
    let request = help_request(&sheet, text, "small:1b");
    assert_eq!(request.model, "small:1b");
    let (_, list) = request.user.split_once("Questions:").expect("a list");
    assert!(list.contains("[2] Sky and sea"), "{list}");
    assert!(!list.contains("3 + 4"), "{list}");
    assert!(
        request.user.contains("3 + 4"),
        "the page is there as a whole"
    );
    assert!(request.json_schema.is_some());
    assert!(matches!(sheet.cards[1].task, Task::Say | Task::Paper));
}
