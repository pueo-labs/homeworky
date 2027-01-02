//! Defects that a review found, and lines that must not keep a page from a child.

use homeworky::early::{
    Answer, Card, Checked, Help, Stand, Task, Worksheet, is_useful, proposed, read_worksheet,
    understand,
};

const KEEP: fn(&Card) -> bool = |c| matches!(c.stand, Stand::Kept(_));

fn cards(text: &str) -> Vec<Card> {
    read_worksheet(text).cards
}

/// What one press gives to the child.
fn offered(text: &str) -> Vec<String> {
    let all = cards(text);
    all.iter()
        .filter(|c| !KEEP(c))
        .map(|c| c.show.clone())
        .collect()
}

fn options(card: &Card) -> &[String] {
    match &card.task {
        Task::Choose { options, .. } => options,
        _ => &[],
    }
}

fn written(text: &str, source: &str, ask: &str, way: &str, choices: &[&str]) -> Worksheet {
    let reply = format!(
        "{{\"questions\":[{{\"id\":\"1\",\"source\":{source:?},\"ask\":{ask:?},\"way\":{way:?},\"choices\":{choices:?},\"needs\":\"nothing\"}}]}}"
    );
    let checked = Checked {
        help: Some(Help::new(text, &reply)),
        ..Checked::default()
    };
    proposed(text, &checked)
}

#[test]
fn two_groups_on_a_line_are_not_one_row() {
    for text in [
        "Count each group.\n\n1. * * *     * * * *\n2. * *     * * * * *\n",
        "Count.\n\n1. \u{2605}\u{2605}\u{2605} \u{2605}\u{2605}\u{2605}\u{2605}\u{2605}\n",
        "Count and write the number.\n\n1. \u{2605}\u{2605}\u{2605}        \u{2605}\u{2605}\u{2605}\u{2605}\u{2605}\n   ____        ____\n",
        "Count.\n\n1. \u{2605} \u{2605} \u{2605}   ___   ___\n",
        "Count the stars. Write how many.\n\n* * * * *\n* * *            ____\n\n* *    ____\n",
    ] {
        for card in cards(text) {
            assert!(
                KEEP(&card) || card.show == "Count." && card.source.starts_with("* *    _"),
                "{text} {card:#?}"
            );
            assert_ne!(card.stand, Stand::Ready, "{text}");
        }
    }
    // One number with rows under each other is one group, but the grown-up looks.
    let rows = cards("Count.\n\n1. * * * * *\n   * * *\n   ___\n");
    assert_eq!((rows[0].answer, &rows[0].stand), (Some(8), &Stand::Check));
}

#[test]
fn a_story_above_sums_is_shown_and_counts() {
    let text = "Ana and Ben had a party with lots of balloons. The wind came and popped some. Each box of balloons holds two.\n\n1. 5 - 3 = ___\n2. 8 - 2 = ___\n";
    let sheet = read_worksheet(text);
    for card in &sheet.cards {
        assert!(card.story.as_deref().expect("story").contains("holds two"));
        assert_ne!(card.stand, Stand::Ready);
    }
    let other = read_worksheet(&text.replace("holds two", "holds three"));
    assert_ne!(sheet.cards[0].mark, other.cards[0].mark);
}

#[test]
fn a_sum_written_downwards_keeps_its_sign() {
    for (sign, show) in [
        ("-", "9 - 4 = ?"),
        ("+", "9 + 4 = ?"),
        ("\u{2212}", "9 - 4 = ?"),
    ] {
        for text in [
            format!("1.  9\n   {sign} 4\n   ___\n"),
            format!("1.  9\n   {sign} 4\n   ----\n"),
            format!("  9\n{sign} 4\n____\n"),
        ] {
            let all = cards(&text);
            assert_eq!(all.len(), 1, "{all:#?}");
            assert_eq!((all[0].show.as_str(), &all[0].stand), (show, &Stand::Ready));
            assert!(all[0].source.contains(['-', '+']), "{}", all[0].source);
        }
    }
    for times in ["x", "\u{d7}"] {
        let all = cards(&format!("1.  9\n   {times} 4\n   ___\n"));
        assert!(all.len() == 1 && KEEP(&all[0]), "{all:#?}");
        assert!(all[0].source.contains(times));
    }
    let two = cards("1.   68      2.   75\n   - 24         - 31\n   ----         ----\n");
    let shown: Vec<&str> = two.iter().map(|c| c.show.as_str()).collect();
    assert_eq!(shown, ["68 - 24 = ?", "75 - 31 = ?"]);
    // Here the lines are choices.
    let list = cards("1. What is 2 + 2?\n- 3\n- 4\n");
    assert!(list.iter().all(|c| c.stand != Stand::Ready), "{list:#?}");
}

#[test]
fn a_model_keeps_signs_names_and_not_in_their_order() {
    let ana = "Ana had 9 apples, gave Ben 4, ate one. Ana has ___ apples.";
    let cat = "The cat is not big but the dog is big. Circle the one that is big. ___";
    let pets = "Circle the pet, a big dog or a small hen. ___";
    for (source, ask, way, choices) in [
        (
            "Write the sum: 5 and 3. ___",
            "Tap the sum: 5 - 3.",
            "number",
            &[][..],
        ),
        (
            ana,
            "Ben had 9 apples, gave Ana 4, ate one. Ana has ___ apples.",
            "number",
            &[],
        ),
        (
            ana,
            "Ana had 4 apples, gave Ben 9, ate one. Ana has ___ apples.",
            "number",
            &[],
        ),
        (
            ana,
            "Ana had 9 apples, gave Ben 4, ate one. Ana has not ___ apples.",
            "number",
            &[],
        ),
        (
            cat,
            "The cat is big but the dog is not big. Tap the one that is big.",
            "one",
            &["cat", "dog"],
        ),
        (
            cat,
            "The cat is big but the dog is big. Tap the one that is big.",
            "one",
            &["cat", "dog"],
        ),
        (
            cat,
            "The cat is not big but the dog is not big. Tap the one that is big.",
            "one",
            &["cat", "dog"],
        ),
        (
            ana,
            "Ana and Ben had 9 apples, gave Ben 4, ate one. Ana has ___ apples.",
            "number",
            &[],
        ),
        (
            pets,
            "Tap the pet, a big dog or a small hen.",
            "one",
            &["big hen", "small dog"],
        ),
        (
            "9 pennies - 4 pennies = ___ \u{a2}",
            "9 pennies + 4 pennies = ___ \u{a2}",
            "number",
            &[],
        ),
        (
            "2 cats x 3 cats = ___ cats",
            "2 cats + 3 cats = ___ cats",
            "number",
            &[],
        ),
    ] {
        let text = format!("1. {source}\n");
        let own = read_worksheet(&text);
        assert_eq!(
            written(&text, source, ask, way, choices).cards,
            own.cards,
            "{ask}"
        );
    }
    // The same words in the same order are fine.
    let text = format!("1. {cat}\n");
    let ask = "The cat is not big but the dog is big. Tap the one that is big.";
    let sheet = written(&text, cat, ask, "one", &["cat", "dog"]);
    assert_eq!(sheet.cards[0].stand, Stand::Check);
    let text = format!("1. {pets}\n");
    let ask = "Tap the pet, a big dog or a small hen.";
    let sheet = written(&text, pets, ask, "one", &["a big dog", "a small hen"]);
    assert_eq!(sheet.cards[0].stand, Stand::Check);
}

#[test]
fn a_question_cut_in_two_gets_names_that_are_free() {
    let text = "1. Circle the cat and say what it eats here ok. Tell why dogs bark loud.\n1a. 3 + 4 = ___\n";
    let part = |source: &str, ask: &str| {
        format!(
            "{{\"id\":\"1\",\"source\":{source:?},\"ask\":{ask:?},\"way\":\"say\",\"choices\":[],\"needs\":\"nothing\"}}"
        )
    };
    let reply = format!(
        "{{\"questions\":[{},{}]}}",
        part(
            "Circle the cat and say what it eats here ok.",
            "Tap the cat and say what it eats here ok."
        ),
        part("Tell why dogs bark loud.", "Tell why dogs bark loud.")
    );
    let help = Some(Help::new(text, &reply));
    let sheet = proposed(
        text,
        &Checked {
            help,
            ..Checked::default()
        },
    );
    let mut ids: Vec<&str> = sheet.cards.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids.len(), 3, "{ids:?}");
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 3, "{ids:?}");
}

#[test]
fn questions_about_a_picture_wait_also_with_choices() {
    for text in [
        "1. How many apples?      3    4    5\n",
        "1. What comes next?      circle    square    triangle\n",
        "1. What sound do you hear first?    b    m    s\n",
        "1. Circle the first sound.     b    d    m\n",
        "1. Circle the shape that comes next.     star    moon    sun\n",
        "1. Who is sad?     Tom    Ana    Ben\n",
        "1. Which is longer?     pencil    crayon\n",
        "1. There are 5 frogs on a log. 2 more come. How many frogs are there now?\n2. Then 2 frogs hop away and 1 frog comes back. How many frogs are there now?\n",
    ] {
        let last = cards(text).pop().expect("one");
        assert!(KEEP(&last), "{last:#?}");
    }
    assert_eq!(
        offered("1. How many sides does a triangle have?   2   3   4\n").len(),
        1
    );
}

#[test]
fn a_story_ends_at_a_new_title() {
    let text = "The Red Hat\n\nTim has a red hat. The wind took the hat. A dog got the hat. Tim ran to the dog.\n\n1. Who got the hat?\n\nNan's Hat\n\n2. What color is the hat?\n";
    let all = cards(text);
    assert!(all[0].story.is_some() && !KEEP(&all[0]));
    assert!(all[1].story.is_none() && KEEP(&all[1]), "{:#?}", all[1]);
    let same = text.replace("Nan's Hat", "Part 2");
    assert!(cards(&same)[1].story.is_some());
}

#[test]
fn a_question_that_goes_on_says_the_one_before_it() {
    let text = "1. Count the apples (apple, apple, apple) ___ If we add 3 more apples, how many apples are there in total? ___\n";
    let all = cards(text);
    assert_eq!(all[1].answer, Some(6));
    assert_eq!(
        all[1].show,
        "Count the apples. If we add 3 more apples, how many apples are there in total?"
    );
    assert!(all[1].say.starts_with("Count the apples."));
}

#[test]
fn signs_are_spoken_and_understood() {
    let card = &cards("Write <, > or =.\n\n1. 14 ___ 41\n")[0];
    assert_eq!(
        card.say,
        "Which sign goes between 14 and 41? less than. greater than. equals."
    );
    for (said, sign) in [
        ("less than", "<"),
        ("it is greater", ">"),
        ("equal", "="),
        ("bigger than", ">"),
    ] {
        let answer = Some(Answer::Chosen(vec![sign.into()]));
        assert_eq!(understand(card, said), answer, "{said}");
    }
}

#[test]
fn a_small_word_is_no_answer_for_a_word_box() {
    let text = "Word Box:  sun   frog   milk\n\nFill in the blank with a word from the box.\n\n1. I drink ___ with my lunch.\n";
    let card = &cards(text)[0];
    assert_eq!(options(card).len(), 3);
    for said in ["a", "um a", "b"] {
        assert_eq!(understand(card, said), None, "{said}");
    }
    let card = &cards("1. Which is a pet?\n   A. lion\n   B. dog\n   C. whale\n")[0];
    assert_eq!(
        understand(card, "a"),
        None,
        "a child starts many sentences so"
    );
    let lion = Some(Answer::Chosen(vec!["lion".into()]));
    assert_eq!(understand(card, "letter a"), lion);
    let dog = Some(Answer::Chosen(vec!["dog".into()]));
    assert_eq!(understand(card, "b"), dog);
}

#[test]
fn a_round_mark_is_no_part_of_a_choice() {
    for text in [
        "1. Which one is a pet?\n   o lion   o dog   o whale\n",
        "1. Which one is a pet?\n   o lion\n   o dog\n   o whale\n",
    ] {
        assert_eq!(options(&cards(text)[0]), ["lion", "dog", "whale"]);
    }
}

#[test]
fn lines_that_change_nothing_are_shown_and_block_nothing() {
    let sums = "1. 7 + 6 = ___\n2. 15 - 8 = ___\n";
    for line in [
        "Mrs. Alvarez - Grade 1",
        "WEEKLY HOMEWORK          Mr. Patel, Grade 1",
        "Show your work with pictures or numbers.",
        "Show your thinking.",
        "Check your work with a friend.",
    ] {
        for text in [format!("{line}\n\n{sums}"), format!("{sums}\n{line}\n")] {
            let sheet = read_worksheet(&text);
            assert!(
                sheet.cards.iter().all(|c| c.stand == Stand::Check),
                "{text} {sheet:#?}"
            );
            let told = format!("{} {}", sheet.notes.join(" "), sheet.cards[0].above);
            assert!(
                told.contains(line.split("   ").next().expect("one")),
                "{told}"
            );
        }
    }
    let drawing = format!("{sums}\nDraw a picture to show 3 + 5.\n");
    let sheet = read_worksheet(&drawing);
    assert!(sheet.cards.iter().all(|c| c.stand == Stand::Check));
    assert!(sheet.notes.join(" ").contains("Draw a picture"));
    let fact = "Living things grow, need food and water, and make more of their own kind.\n\n1. Is a dog a living thing?   yes   no\n";
    assert_eq!(offered(fact).len(), 1);
}

#[test]
fn lines_that_may_change_the_task_still_block() {
    let sums = "1. 7 + 6 = ___\n2. 15 - 8 = ___\n";
    for line in [
        "Do Only Even Numbers",
        "Turn every plus into a minus.",
        "Work backwards.",
        "Skip the odd ones.",
        "Skip Odd Numbers",
        "Write one less than the answer.",
        "Today plus means minus.",
        "Each box holds two.",
        "Color the even answers red.",
        "Cross out the second problem.",
        "Color by number.",
        "1 = red    2 = blue    3 = green",
        "Max the monster is hungry. Max eats one cookie from every plate. Write how many cookies are left.",
        "A plus is a minus today.",
        "The bears are very hungry.",
        "The answers are all one too big.",
        "Show your work, then add one.",
        "Draw a line under the bigger one.",
        "Color the sums that make 10.",
    ] {
        for text in [format!("{line}\n\n{sums}"), format!("{sums}\n{line}\n")] {
            assert_eq!(offered(&text).len(), 0, "{text}");
        }
    }
    // Facts stand beside a question, and orders do not.
    for line in [
        "Yes means no and no means yes.",
        "Pretend cats are dogs.",
        "All answers are yes.",
        "Skip animals and plants.",
    ] {
        let text = format!("{line}\n\n1. Is a dog a living thing?   yes   no\n");
        assert_eq!(offered(&text).len(), 0, "{text}");
    }
    // A drawing at the top may be what the numbers are for.
    assert_eq!(
        offered(&format!("Draw a picture for each.\n\n{sums}")).len(),
        0
    );
}

#[test]
fn common_directions_give_questions() {
    let count = "Counting\n\nCount the stars. Write how many.\n\n* * * * *            ____\n\n* * *                ____\n";
    assert_eq!(offered(count), ["Count.", "Count."]);
    let truth = "True or False\nWrite T if the sentence is true. Write F if it is false.\n\n1. A square has four sides. ___\n2. A cube is a flat shape. ___\n";
    assert_eq!(offered(truth).len(), 2);
    let rhyme = "Circle the two words that rhyme in each row.\n\n1. cat    dog    hat\n";
    assert_eq!(offered(rhyme), ["Tap the two words that rhyme."]);
    let sides =
        "Living and Nonliving\n\nWrite L for living or N for nonliving.\n\n___ dog\n___ rock\n";
    assert_eq!(
        offered(sides),
        [
            "Dog. Tap L for living or N for nonliving.",
            "Rock. Tap L for living or N for nonliving."
        ]
    );
    let even = cards("Write even or odd.\n\n1. 4 ______\n2. 7 ______\n");
    assert_eq!(
        (even[0].show.as_str(), options(&even[0])),
        (
            "4. Tap even or odd.",
            &["even".to_owned(), "odd".to_owned()][..]
        )
    );
    assert!(!KEEP(&even[0]));
    let is = cards("Write is or are.\n\n1. The dogs ___ big.\n");
    assert_eq!(
        (is[0].show.as_str(), options(&is[0]).len()),
        ("The dogs ___ big.", 2)
    );
    let near = "Write the number that comes before.\n1. ____ 15\n\nWrite the number that comes after.\n2. 18 ____\n3. ____ 18\n";
    assert_eq!(
        offered(near),
        [
            "What number comes before 15?",
            "What number comes after 18?"
        ]
    );
    assert_eq!(
        offered("1. 4 tens and 6 ones = ___\n2. 34 = ___ tens ___ ones\n"),
        ["4 tens and 6 ones = ?"]
    );
    let me = "All About Me\n\n1. My favorite color is ___.\n2. I like to eat ___.\n3. I am ___ years old.\n4. I see a ___.\n5. The dog is ___.\n";
    assert_eq!(offered(me).len(), 3, "{:?}", offered(me));
    let row = cards("1. Circle the vowels.   a   b   e   t   o\n");
    assert!(matches!(&row[0].task, Task::Choose { many: true, options } if options.len() == 5));
    let story = "Leo got a new kitten. She is gray with white paws. Leo named her Mittens.\n\nAnswer the questions about the story.\n\n1. Who named the kitten? ___\n";
    assert_eq!(offered(story).len(), 1);
    // Without the story they wait.
    assert_eq!(
        offered("Answer the questions about the story.\n\n1. Do cats sleep?   yes   no\n").len(),
        0
    );
}

#[test]
fn a_model_is_offered_only_when_something_is_kept() {
    assert!(!is_useful(&read_worksheet("1. Is a dog big or small?\n")));
    assert!(is_useful(&read_worksheet("1. The sky is ___ and blue.\n")));
}

#[test]
fn a_model_cannot_answer_for_a_line_by_saying_it_again() {
    // More stars stand above, and "only" is about which questions to do.
    let stars =
        "Count the stars. Write how many.\n\n* * * * *\n* * *            ____\n\n* *    ____\n";
    let even = "Do Only Even Numbers\n\n1. 3 + 4 = ___\n";
    for (text, source, ask) in [
        (stars, "* * * ___", "Count the stars. * * * ___"),
        (even, "3 + 4 = ___", "Do Only Even Numbers. 3 + 4 = ___"),
    ] {
        let sheet = written(text, source, ask, "number", &[]);
        assert!(KEEP(&sheet.cards[0]), "{:#?}", sheet.cards[0]);
    }
    let text = "Color by number.\n1 = red    2 = blue\n\n1. 1 + 1 = ___\n";
    let ask = "Color by number. 1 = red, 2 = blue. 1 + 1 = ___";
    let sheet = written(text, "1 + 1 = ___", ask, "number", &[]);
    assert!(KEEP(&sheet.cards[0]), "the color is the answer");
    let text = "1. Write the time: half past three ____\n";
    let quote = "Write the time: half past three ___";
    let ask = "Write the time: half past three.";
    let sheet = written(text, quote, ask, "number", &[]);
    assert_eq!(sheet.cards[0].task, Task::Paper, "no button says 3:30");
    let text = "Say it with a friend please.\n\n1. 3 + 4 = ___\n";
    let ask = "Say it with a friend please. 3 + 4 = ___";
    let sheet = written(text, "3 + 4 = ___", ask, "number", &[]);
    assert_eq!(sheet.cards[0].stand, Stand::Check);
}

#[test]
fn other_words_for_the_same_task_block_nothing() {
    for line in [
        "Find each sum.",
        "Solve. Use the space to show how you got your answer.",
        "Read each problem. Write a number sentence and solve.",
        "Work out each problem.",
    ] {
        let text = format!(
            "{line}\n\n1. 7 + 6 = ___\n2. Lily had 10 stickers. She gave 4 to Omar. How many stickers does Lily have now?\n"
        );
        let sheet = read_worksheet(&text);
        assert!(
            sheet.cards.iter().all(|c| c.stand == Stand::Check),
            "{sheet:#?}"
        );
        assert!(
            sheet.cards.iter().all(|c| c.above.contains(line)),
            "it is shown"
        );
    }
    for line in [
        "Find each difference.",
        "Write the last digit of each sum.",
        "Find the sum. Write one more.",
        "Solve. Color the even ones.",
        "Use the picture to solve.",
        "Write each answer backwards.",
        "Solve these in order from smallest to biggest.",
        "Find each sum, then double it.",
        "Write a story for each sum.",
        "Solve and color each sum.",
    ] {
        let text = format!("{line}\n\n1. 7 + 6 = ___\n");
        assert_eq!(offered(&text).len(), 0, "{text}");
    }
    // The child hears what to do with a clue.
    let clue = &cards(
        "teacher     firefighter     doctor\n\nRead each clue. Write the name of the helper.\n\n1. I put out fires. ______\n",
    )[0];
    assert_eq!(clue.stand, Stand::Check);
    assert_eq!(
        clue.show,
        "Read each clue. Tap the name of the helper. I put out fires."
    );
    let same =
        &cards("big   small   tall\n\nWrite a word that means the same.\n\n1. large ____\n")[0];
    assert_eq!(same.show, "Tap a word that means the same. Large.");
    let more = "cat   dog   pig\n\nUse each word in a sentence.\n\n1. cat ____\n2. dog ____\n";
    assert_eq!(offered(more).len(), 0);
    assert!(
        clue.say
            .starts_with("Read each clue. Tap the name of the helper. I put out fires.")
    );
}

#[test]
fn sums_beside_each_other_are_read_downwards() {
    let text = "   45         63         28\n + 12       - 21       +  4\n ----       ----       ----\n\n   7    5\n  -3   +4\n";
    assert_eq!(
        offered(text),
        [
            "45 + 12 = ?",
            "63 - 21 = ?",
            "28 + 4 = ?",
            "7 - 3 = ?",
            "5 + 4 = ?"
        ]
    );
    assert_eq!(cards(text)[1].source, "63\n-21");
    for odd in [
        "  45    63\n+ 12\n----\n",
        "  45    63\n x 2   + 1\n",
        "  4    6    8\n+ 1  + 2\n---  ---\n",
        "  4    6\n +1   +2   +3\n",
    ] {
        assert_eq!(offered(odd).len(), 0, "{odd}");
    }
}

#[test]
fn sounds_and_day_and_night_need_no_picture() {
    assert_eq!(
        offered("Circle the word with the short o sound.\n\n1. cat   hot   pin\n").len(),
        1
    );
    assert_eq!(
        offered("1. Is it light or dark at night?\n"),
        ["Is it light or dark at night?"]
    );
    assert_eq!(offered("1. Is it big or small?\n").len(), 0);
    let text = "Word Bank:   rain   snow   wind\n\nUse a word from the word bank to finish each sentence.\n\n1. We can build a man out of ____.\n\nWhat is your favorite weather? ______\n";
    assert_eq!(cards(text)[1].task, Task::Say);
    let text = "Word Bank:   who   what   when\n\nFill in the blank with a word from the word bank.\n\n1. ___ is your name?\n";
    assert_eq!(options(&cards(text)[0]).len(), 3);
}

#[test]
fn a_question_under_true_or_false_is_not_true_or_false() {
    let text = "Circle True or False.\n\n1. Ice is cold.   True   False\n2. What do bees make? ____\n3. Do cats bark? ____\n";
    let all = cards(text);
    assert_eq!(options(&all[0]).len(), 2);
    for card in &all[1..] {
        assert!(options(card).is_empty() || KEEP(card), "{card:#?}");
    }
    assert!(options(&all[1]).is_empty(), "{:#?}", all[1]);
}

#[test]
fn an_answer_that_has_no_button_is_not_asked_for() {
    for text in [
        "1. What is 100 more than 250? ____\n",
        "1. What is 10 more than 95? ____\n",
        "1. Ana has 60 cents. Ben has 50 cents. How many cents do they have in all?\n",
    ] {
        assert_eq!(offered(text).len(), 0, "{text}");
    }
    assert_eq!(offered("1. What is 10 more than 25? ____\n").len(), 1);
}

#[test]
fn more_directions_that_teachers_write() {
    let gaps = "Choose the correct word to complete each sentence.\n\n1. I ______ a big dog.   (see, sea)\n";
    assert_eq!(offered(gaps), ["I ___ a big dog."]);
    let count = "Count by ones. Fill in the missing numbers.\n\n1. 11, 12, ____, 14\n";
    assert_eq!(offered(count).len(), 1);
    let float = "Will it sink or float in water? Write S for sink or F for float.\n\n____ rock\n";
    assert_eq!(
        offered(float),
        ["Rock. Will it sink or float in water? Tap S for sink or F for float."]
    );
    let homes =
        &cards("Where does each animal live? Circle the answer.\n\n1. bird   nest   cave   pond\n")
            [0];
    assert_eq!(options(homes), ["nest", "cave", "pond"]);
    assert_eq!(homes.show, "Bird. Where does each animal live?");
    assert_eq!(homes.stand, Stand::Check);
    assert_eq!(
        offered("Write the answer.\n\n1. Is 15 odd or even? ___\n").len(),
        1
    );
    assert_eq!(
        offered("Write the number that comes before.\n\n1. ___ 0\n").len(),
        0
    );
    assert_eq!(offered("1. 10, 20, ____, 40, 50\n").len(), 1);
    assert_eq!(
        offered("Write the missing part.\n\n1. 9 = 4 + ____\n"),
        ["4 + ? = 9"]
    );
    assert_eq!(offered("1. ____ = 3 + 4\n"), ["3 + 4 = ?"]);
    let odd = &cards("1. Is 15 odd or even? ____\n")[0];
    assert!(options(odd) == ["odd", "even"] && !KEEP(odd));
    // These still wait.
    for line in [
        "Look at the picture. Write S for sink or F for float.",
        "Choose the wrong word to complete each sentence.",
    ] {
        assert_eq!(
            offered(&format!("{line}\n\n1. ____ rock\n")).len(),
            0,
            "{line}"
        );
    }
}

#[test]
fn optional_help_and_talk_at_home_block_nothing() {
    for line in [
        "Use counters if you need help.",
        "Subtract. Use a number line if you need it.",
        "Find the missing addend.",
    ] {
        let text = format!("{line}\n\n1. 9 - ____ = 4\n");
        assert_eq!(offered(&text), ["9 - ? = 4"], "{line}");
    }
    for last in [
        "Explain to someone at home how you found your answers.",
        "Color the rainbow on the back of this page.",
    ] {
        let text = format!("1. 4 + ____ = 9\n\n{last}\n");
        assert_eq!(offered(&text), ["4 + ? = 9"], "{last}");
    }
    for last in [
        "Explain to someone at home why you added one to your answers.",
        "Color the answers on the back of this page.",
        "Color the biggest.",
        "Use the opposite sign if you need help.",
    ] {
        let text = format!("1. 4 + ____ = 9\n\n{last}\n");
        assert_eq!(offered(&text).len(), 0, "{last}");
    }
}

#[test]
fn two_sentences_that_tell_something_are_a_story() {
    let text = "Rosa invited 8 friends to her party. 3 friends could not come.\n\n1. How many friends came to the party? ____\n\nRosa had 12 balloons. 5 balloons popped.\n\n2. How many balloons are left? ____\n";
    let all = cards(text);
    let story = |i: usize| all[i].story.clone().unwrap_or_default();
    assert!(all.iter().all(|c| c.stand == Stand::Check), "{all:#?}");
    assert!(story(0).contains("3 friends could not come."));
    assert!(story(1).contains("5 balloons popped.") && !story(1).contains("party"));
    // The sum does not need it, so it may change the sum.
    let text = "Ann gives 2 extra for luck. Ben takes 1 away from it.\n\n1. 3 + 4 = ____\n";
    assert_eq!(offered(text).len(), 0);
    // These are about the sheet, and not a story.
    let text = "Every answer grows by 1 today. 3 plus 4 makes 8 here.\n\n1. 3 + 4 = ____\n";
    assert_eq!(offered(text).len(), 0);
}

#[test]
fn rows_and_pairs_of_words_under_one_direction() {
    let odd = "Read the words. Circle the word that does not belong.\n\n1. cat   hat   dog   bat\n";
    assert_eq!(offered(odd), ["Tap the word that does not belong."]);
    let season = "Write winter or summer for each one.\n\n1. making a snowman ______\n";
    let card = &cards(season)[0];
    assert_eq!(options(card), ["winter", "summer"]);
    assert_eq!(card.stand, Stand::Check);
    let color = "Color Words\n\n1. What color is a banana?   red   yellow   blue\n";
    assert_eq!(offered(color), ["What color is a banana?"]);
}
