//! What the lines around a question do to it: a child gets a question only when the whole page
//! near it is understood, and nothing on the page disappears.

use homeworky::early::{Answer, Card, Stand, Task, Worksheet, read_worksheet, understand};

/// The questions that one press gives to the child.
fn offered(sheet: &Worksheet) -> impl Iterator<Item = &Card> {
    sheet
        .cards
        .iter()
        .filter(|c| !matches!(c.stand, Stand::Kept(_)))
}

/// What a child would see after one press, as `name: question`.
fn shown(text: &str) -> Vec<String> {
    offered(&read_worksheet(text))
        .map(|c| format!("{}: {}", c.id, c.show))
        .collect()
}

fn nothing_shown(text: &str) {
    assert_eq!(shown(text), Vec::<String>::new(), "{text}");
}

/// Everything the grown-up can read about the page.
fn all_text(sheet: &Worksheet) -> String {
    format!("{sheet:?}")
}

fn choices(text: &str) -> Vec<String> {
    let sheet = read_worksheet(text);
    let card = offered(&sheet).next().expect("a question");
    match &card.task {
        Task::Choose { options, .. } => options.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_long_question_is_never_cut() {
    let long = "1. On Saturday morning Grandma took Rosa and her little brother to the farm on the hill to pick big red apples from the old trees. Rosa put 12 apples in her basket and her little brother put 7 apples in his own small basket before lunch. How many apples did they pick?";
    let sheet = read_worksheet(long);
    for card in &sheet.cards {
        assert!(
            card.show.ends_with("How many apples did they pick?"),
            "{}",
            card.show
        );
    }
    let card = offered(&sheet).next().expect("a question");
    assert!(
        card.say.ends_with("How many apples did they pick?"),
        "{}",
        card.say
    );
}

#[test]
fn questions_after_answers_or_grading_are_kept() {
    for end in [
        "Answers:",
        "Grading",
        "Answers: sun, moon, star",
        "Answer Key",
    ] {
        let text = format!(
            "1. 2 + 2 = ___\n\n{end}\n\n2. Circle the animal that swims: fish, hen\n3. Draw the moon"
        );
        let sheet = read_worksheet(&text);
        assert_eq!(sheet.cards.len(), 3, "{end}: {:#?}", sheet.cards);
        assert!(all_text(&sheet).contains("Draw the moon"), "{end}");
    }
    let sheet = read_worksheet("1. 2 + 2 = ___\n\nAnswer Key\n1. 4\n");
    assert_eq!(sheet.cards.len(), 1);
    assert!(all_text(&sheet).contains("1. 4"), "{:?}", sheet.notes);
}

#[test]
fn a_direction_that_is_not_understood_stops_its_section() {
    for above in [
        "Round each number to the nearest ten. Then add.",
        "Write the number that is one more than the answer.",
        "Add 10 to each sum.",
        "Escribe uno menos que la respuesta.",
        "Suma.",
        "Solve. Skip the last one.",
        "Solve these backwards.",
        "Time: write one less",
        "Example: 3 + 4 = 8",
    ] {
        nothing_shown(&format!("{above}\n\n1. 34 + 25 = ___\n2. 5 + 3 = ___\n"));
        // Below it, right under a question, and after the last one.
        let between = format!("1. 34 + 25 = ___\n\n{above}\n\n2. 5 + 3 = ___\n");
        assert_eq!(shown(&between), ["1: 34 + 25 = ?"]);
        assert_eq!(read_worksheet(&between).for_child().count(), 0);
        nothing_shown(&format!("1. 34 + 25 = ___\n{above}\n2. 5 + 3 = ___\n"));
        nothing_shown(&format!("1. 34 + 25 = ___\n2. 5 + 3 = ___\n\n{above}\n"));
    }
    // A title may say something too. It is shown, and nothing goes to the child without a look.
    for title in ["Estimation", "Title: Ten more"] {
        let sheet = read_worksheet(&format!("{title}\n\n1. 34 + 25 = ___\n"));
        assert_eq!(sheet.for_child().count(), 0, "{title}");
        assert!(sheet.notes[0].contains(title), "{:?}", sheet.notes);
    }
    for above in [
        "Choose two answers for each question.",
        "Pick the one that isn't true.",
        "Find the word that doesn't fit.",
        "Circle yes or no.",
        "Add.",
    ] {
        nothing_shown(&format!(
            "{above}\n\n1. Which animal can swim?\n   A. fish\n   B. cow\n"
        ));
    }
    // The top and the end of a page speak for all its parts.
    let parts = "Add.\n1. 2 + 2 = ___\n\nSubtract.\n2. 5 - 1 = ___\n";
    assert_eq!(shown(parts).len(), 2);
    nothing_shown(&format!("{parts}\nWrite each answer backwards.\n"));
    nothing_shown(&format!("Write each answer backwards.\n\n{parts}"));
    // One answer is asked for, and the question wants several.
    nothing_shown(
        "Circle the correct answer.\n1. Which animals can fly?\n   A. bird\n   B. bat\n   C. cow\n",
    );
    nothing_shown(
        "Read the questions. Circle the correct answer.\n1. Which animals can fly?\n   A. bird\n   B. bat\n   C. cow\n",
    );
    nothing_shown(
        "Circle the correct answer. Circle all that apply.\n1. Which animal can fly?\n   A. bird\n   B. cow\n",
    );
    // A harmless sentence beside a direction does not switch the direction off.
    nothing_shown("Do your best. Subtract.\n1. 2 + 3 = ___\n");
    nothing_shown("1. 2 + 2 = ___\n2. For questions 3 to 6, write one less.\n3. 5 + 3 = ___\n");
}

#[test]
fn a_direction_that_is_understood_is_followed() {
    for above in [
        "Solve.",
        "Add.",
        "Add or subtract. Write the answer.",
        "Part 1: Add.",
        "Mrs. Lee",
        "Addition Within 20",
    ] {
        assert_eq!(
            shown(&format!("{above}\n\n1. 5 + 3 = ___\n")),
            ["1: 5 + 3 = ?"],
            "{above}"
        );
    }
    // The sign and the direction do not agree.
    nothing_shown("Subtract.\n\n1. 5 + 3 = ___\n");
    let sheet = read_worksheet(
        "Circle all the correct answers.\n\n1. Which animal has four legs?\n   A. dog\n   B. cat\n   C. bird\n",
    );
    let card = offered(&sheet).next().expect("a question");
    assert!(
        matches!(card.task, Task::Choose { many: true, .. }),
        "{card:?}"
    );
    assert!(card.say.contains("all"), "{}", card.say);
}

#[test]
fn choices_keep_their_words_together() {
    assert_eq!(
        choices("1. Circle the animals: polar bear  desk  sea lion  lamp"),
        ["polar bear", "desk", "sea lion", "lamp"]
    );
    // With one space between all words nobody can tell where a choice ends.
    nothing_shown("1. Circle the animals: polar bear desk lamp");
    nothing_shown("1. Which animal can fly?   bird   fish   Circle it.");
    nothing_shown("1. Which one is a fruit?   apple   shoe   2 points");
}

#[test]
fn a_question_about_a_story_needs_that_story() {
    // The last question is about the first story and stands under the second one. Only a person
    // can tell, so it is shown with the story that the child would hear.
    let two = "Read the story.\n\nAna has a red hat. Leo has a blue hat.\n\n1. Who has a red hat?\n\nRead the story.\n\nLeo lost his hat. Ana found it under the bed.\n\n2. Where was the hat?\n3. Who has a red hat?\n";
    assert_eq!(
        shown(two),
        [
            "1: Who has a red hat?",
            "2: Where was the hat?",
            "3: Who has a red hat?"
        ]
    );
    assert_eq!(read_worksheet(two).for_child().count(), 0);
    let waits = read_worksheet(two).cards.pop().expect("card");
    assert!(waits.story.expect("story").starts_with("Leo lost"));
    // The child gets the story without its title.
    nothing_shown(
        "Read the story.\n\nNina has a pet bird named Kiwi. Nina feeds Kiwi seeds every day.\n\n1. Why is the title a good title?\n",
    );
    // The box of the story, and the box on the paper.
    let box_story = "Read the story.\n\nBen found a frog by the pond. He put it in a box. The frog was sad.\n\n";
    assert_eq!(
        shown(&format!(
            "{box_story}1. Was the frog in the box?   yes   no\n"
        ))
        .len(),
        1
    );
    nothing_shown(&format!(
        "{box_story}1. Which word is in the box?\n   A. frog\n   B. pond\n"
    ));
    let passage = "Sam and his dog Max were at the park. The sky got dark.\nThey ran to the barn.";
    let ask = "1. Where did Sam run?\n   A. the barn\n   B. the school\n2. Was the sky dark?   yes   no\n";
    // Without "Read the story." it may still be one. The grown-up sees it above the question.
    let sheet = read_worksheet(&format!("{passage}\n\n{ask}"));
    assert!(sheet.cards.iter().all(|c| c.story.is_some()), "{sheet:?}");
    assert_eq!(sheet.for_child().count(), 0);
    nothing_shown(ask);
    let told = format!("Read the story.\n\n{passage}\n\n{ask}");
    let sheet = read_worksheet(&told);
    assert_eq!(offered(&sheet).count(), 2, "{:#?}", sheet.cards);
    for card in offered(&sheet) {
        let story = card.story.as_deref().expect("the story");
        assert!(
            story.contains("dog Max") && story.ends_with("barn."),
            "{story}"
        );
    }
    // Without a story of its own, a part may still be about the last one. It is shown.
    let parts = format!(
        "Part 1: Read the story.\n{passage}\n\n1. 2 + 2 = 4\n\nPart 2\n2. Where did Sam run?\n   A. park\n   B. barn\n"
    );
    let sheet = read_worksheet(&parts);
    assert_eq!(sheet.for_child().count(), 0);
    assert!(
        sheet
            .cards
            .iter()
            .any(|c| c.show == "Where did Sam run?" && c.story.is_some())
    );
    // A second passage takes the place of the first.
    let sheet = read_worksheet(&format!(
        "{told}\nThe Fox\nA fox is red. He lives in a den. He eats mice.\n\n3. Where does the fox live?\n   A. den\n   B. nest\n"
    ));
    let story = |at: usize| sheet.cards[at].story.clone().unwrap_or_default();
    assert!(story(1).contains("Max") && !story(1).contains("den"));
    assert!(story(2).contains("den") && !story(2).contains("Max"));
    // The story is on another page.
    nothing_shown("Read the story.\n\n1. What do bees make?\n");
}

#[test]
fn a_long_story_stays_whole() {
    let text = format!(
        "Read the story. Then answer the questions.\n\n{}\"Is this your kite?\" asked the old man.\n{}At last Nina was glad.\n\n1. Who was glad?\n",
        "Nina walked up the hill with her kite in the wind.\n".repeat(30),
        "They went home.\n".repeat(20),
    );
    let sheet = read_worksheet(&text);
    let card = offered(&sheet).next().expect("a question");
    let story = card.story.as_deref().expect("story");
    assert!(story.ends_with("At last Nina was glad."), "{story}");
    assert_eq!(story.matches("They went home.").count(), 20);
}

#[test]
fn headers_leave_a_note() {
    for header in [
        "Title: Opposites",
        "Title: Number Practice",
        "Time: 10 minutes",
        "Class: use one less",
        "Name: Date: First Grade Math",
        "Name: ____   Week 12",
    ] {
        let sheet = read_worksheet(&format!("{header}\n\n1. 2 + 2 = ___\n"));
        let rest = header.rsplit([':', '_']).next().unwrap_or_default().trim();
        assert!(all_text(&sheet).contains(rest), "{header}: {sheet:?}");
    }
}

#[test]
fn a_question_that_goes_on_from_the_last_one_is_not_asked_alone() {
    for second in [
        "Then 3 ducks come back. How many ducks are in the pond now?",
        "Now she gets 5 more. How many stickers does she have now?",
        "She gets 5 stickers. How many stickers does she have?",
        "3 more ducks come. How many ducks are there now?",
        "Use your answer from number 1. If 3 come back, how many are there?",
    ] {
        let sheet = read_worksheet(&format!(
            "1. There are 9 ducks in the pond. 4 swim away. How many ducks are left?\n2. {second}\n"
        ));
        let ids: Vec<&str> = offered(&sheet).map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["1"], "{second}");
    }
}

#[test]
fn titles_and_examples_are_not_asked() {
    for title in [
        "Which One Does Not Belong?",
        "What Is the Weather Like Today?",
        "Example: Which one is a fruit? apple, car",
        "Who Am I?",
    ] {
        let sheet = read_worksheet(&format!("{title}\n\n1. 3 + 4 = ___\n"));
        assert!(offered(&sheet).all(|c| c.show == "3 + 4 = ?"), "{title}");
        // The child gets the sum only after a look.
        assert_eq!(sheet.for_child().count(), 0, "{title}");
        assert!(all_text(&sheet).contains(title), "{title}");
    }
}

#[test]
fn a_question_about_something_only_the_page_shows_is_not_asked() {
    for question in [
        "Where is the cat?",
        "What is the girl doing?",
        "What color is the barn?",
        "Is the pig in the mud?   yes   no",
        "What did Tom lose?",
        "What is Tom doing?",
        "What happened first?   the rain   the sun",
        "Which one is bigger?   A   B",
        "Which one is red?   the first one   the second one",
        "Who got the cake?",
    ] {
        nothing_shown(&format!("1. {question}\n"));
    }
    for question in [
        "What color is the sky?",
        "What is the opposite of up?",
        "Is the sun hot?   yes   no",
        "What do bees make?",
        "What did you like today?",
        "Which letter is a vowel?   b   e   t",
    ] {
        assert_eq!(shown(&format!("1. {question}\n")).len(), 1, "{question}");
    }
}

#[test]
fn a_question_keeps_its_first_words() {
    for line in [
        "Name ___ three animals that live in the sea.",
        "Number ____ comes after 12.",
        "Score ___ points for your team.",
    ] {
        let sheet = read_worksheet(&format!("{line}\n"));
        let first = line.split(' ').next().unwrap_or_default();
        assert!(
            sheet.cards[0].source.starts_with(first),
            "{:?}",
            sheet.cards
        );
    }
}

#[test]
fn a_short_english_question_is_english() {
    assert_eq!(
        shown("1. Can a fish swim?   yes   no\n"),
        ["1: Can a fish swim?"]
    );
}

#[test]
fn no_i_dont_know_is_no_answer() {
    let sheet = read_worksheet("1. Is ice cold? (yes/no)\n");
    let card = offered(&sheet).next().expect("a question");
    assert_eq!(
        understand(card, "no"),
        Some(Answer::Chosen(vec!["No".into()]))
    );
    for said in [
        "No I don't know",
        "I don't know no",
        "no, I do not know",
        "yes I don't know",
        "know",
        "don't know",
    ] {
        assert_eq!(understand(card, said), None, "{said}");
    }
}

#[test]
fn only_a_story_is_taken_as_the_story() {
    let ask = "1. What happened first?\n2. Who came home?\n";
    for line in [
        "(Our story this week is in your red folder.)",
        "Turn to page 12 in your reader.",
        "Be careful! This time mark the answer that is wrong.",
        "Do not circle the right answer. Circle the wrong one.",
    ] {
        let text = format!("Read the story.\n\n{line}\n\n{ask}");
        let sheet = read_worksheet(&text);
        assert!(sheet.cards.iter().all(|c| c.story.is_none()), "{sheet:#?}");
        // The grown-up sees the line, as the reason why the questions are kept.
        for card in &sheet.cards {
            assert!(
                matches!(&card.stand, Stand::Kept(why) if why.contains(&line[..20])),
                "{card:#?}"
            );
        }
    }
    // With no story at all, that is the reason.
    let sheet = read_worksheet(&format!("Read the story.\n\n{ask}"));
    for card in &sheet.cards {
        assert!(
            matches!(&card.stand, Stand::Kept(why) if why.contains("story is not on this page")),
            "{card:#?}"
        );
    }
}

#[test]
fn choices_in_two_columns_stay_with_their_question() {
    let text = "1. Which is a pet?          2. Which is a fruit?\n   ( ) dog                     ( ) chair\n   ( ) lion                    ( ) pear\n";
    let sheet = read_worksheet(text);
    let options: Vec<&Task> = sheet.cards.iter().map(|c| &c.task).collect();
    let one = |a: &str, b: &str| Task::Choose {
        options: vec![a.into(), b.into()],
        many: false,
    };
    assert_eq!(options, [&one("dog", "lion"), &one("chair", "pear")]);
    // When the columns do not line up, nobody gets a guess.
    let text =
        "1. Which is a pet?          2. Which is a fruit?\n( ) dog ( ) chair ( ) lion ( ) pear\n";
    nothing_shown(text);
}

#[test]
fn true_and_false_may_stand_at_any_distance() {
    for between in [" ", "  ", "   ", "      ", " / ", " or "] {
        assert_eq!(
            choices(&format!("1. Bees make honey.  True{between}False\n")),
            ["True", "False"],
            "{between:?}"
        );
    }
}

#[test]
fn letters_that_a_direction_explains_are_the_choices() {
    let text = "Circle L for living or N for nonliving.\n\n1. tree     L   N\n2. rock     L   N\n";
    assert_eq!(choices(text), ["L", "N"]);
    assert_eq!(
        shown(text)[1],
        "2: Rock. Tap L for living or N for nonliving."
    );
}

#[test]
fn a_line_after_the_last_question_counts_for_all() {
    let sums = "Add.\n\n1. 5 + 3 = ___\n\nAdd.\n\n2. 4 + 4 = ___\n";
    assert_eq!(read_worksheet(sums).for_child().count(), 2);
    nothing_shown(&format!("{sums}\nNow take one away from each sum.\n"));
    // The same as a numbered line.
    nothing_shown(&format!("{sums}\n3. Now take away instead of adding.\n"));
}

#[test]
fn a_sign_and_its_direction_must_agree() {
    nothing_shown("Add.\n\n1. 5 - 3 = ___\n");
    nothing_shown("Subtract.\n\n1. 5 + 3 = ___\n");
    nothing_shown(
        "Circle the correct answer. Circle all that apply.\n\n1. Which can fly?\n   A. bird\n   B. cow\n",
    );
}

#[test]
fn a_gap_about_something_on_the_page_is_not_asked() {
    for gap in [
        "The picture shows a ___. (cat, dog)",
        "In this box there are ___. (pens, cups)",
        "The ball is ___ the chair. (under, behind)",
    ] {
        nothing_shown(&format!("1. {gap}\n"));
    }
    assert_eq!(
        shown("1. A seed grows into a ___. (plant, rock)\n").len(),
        1
    );
}

#[test]
fn a_question_about_the_past_needs_its_story() {
    for ask in [
        "What did the bear eat?",
        "Were the boys happy? yes / no",
        "Who had the ball?",
    ] {
        nothing_shown(&format!("1. {ask}\n"));
        let text = format!(
            "Read the story.\n\nThe boys had a ball. The bear ate honey. The boys were happy.\n\n1. {ask}\n"
        );
        assert_eq!(shown(&text).len(), 1, "{ask}");
    }
}

#[test]
fn the_name_of_a_word_box_is_no_choice() {
    let text = "Word Bank:  went   said   come\n\nFill in the blank with a word from the word bank.\n\n1. \"Let's play!\" ___ Dad.\n2. We ___ to the zoo.\n3. Write a sentence with one word. ___\n";
    assert_eq!(choices(text), ["went", "said", "come"]);
    assert_eq!(shown(text).len(), 2, "{:?}", shown(text));
}

#[test]
fn what_an_answer_is_counted_in_is_no_question() {
    let text = "1. Omar has 7 trucks. He gives 2 to Ann. How many trucks does he have left?\n   ___ trucks\n";
    let sheet = read_worksheet(text);
    assert_eq!(sheet.cards.len(), 1);
    assert_eq!(sheet.cards[0].stand, Stand::Check);
    assert!(sheet.cards[0].source.ends_with("trucks"));
}
