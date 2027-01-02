//! Worksheets for children who cannot read yet: questions, spoken answers and saved work.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use homeworky::early::{
    Answer, Card, Checked, ChildWork, Choice, Help, Stand, Task, Way, Worksheet, aloud,
    assignment_text, by_hand, decided, is_early, proposed, read_worksheet, school_grade,
    understand,
};
use homeworky::fun::FunTone;
use homeworky::intake::{IntakeRequest, IntakeResult, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::quiz::{AnswerGrade, QuestionKind, generate_quiz_bank, grade_response};
use homeworky::read_aloud::{LocalTtsBackend, SpeechSegment, speak_local_until};
use homeworky::schema::Requirements;
use homeworky::study_guide::{generate_study_guide, lint_quick_lessons};

const EXAMPLE_01: &str = include_str!("../examples/01-kindergarten-counting-and-sorting-en.md");

/// The questions that one press gives to the child.
fn offered(sheet: &Worksheet) -> impl Iterator<Item = &Card> {
    sheet
        .cards
        .iter()
        .filter(|c| !matches!(c.stand, Stand::Kept(_)))
}

/// One line per question: name, kind, known number, choices or text.
fn outline(sheet: &Worksheet) -> Vec<String> {
    sheet.cards.iter().map(outline_of).collect()
}

fn outline_of(c: &Card) -> String {
    let answer = c.answer.map_or("-".into(), |n| n.to_string());
    let kind = match &c.task {
        Task::Number { highest } => format!("number {highest} = {answer}"),
        Task::Choose { options, many } => {
            format!(
                "{} [{}]",
                if *many { "some" } else { "one" },
                options.join("|")
            )
        }
        Task::Say => "say".into(),
        Task::Paper => "paper".into(),
    };
    let kind = match &c.stand {
        Stand::Kept(why) => format!("{kind} ({why})"),
        _ => kind,
    };
    let picture = c.picture.as_ref().map_or(String::new(), |p| {
        format!(
            " {}{:?}-{}{}",
            p.shape,
            p.groups,
            p.taken,
            if p.frame { " frame" } else { "" }
        )
    });
    format!("{} {} :: {}{picture}", c.id, kind, c.show)
}

const SHAPES: &str = "MY MATH PAGE   Name: ________

Count. Write how many.

1) ⭐⭐⭐⭐⭐  ____
2) How many hearts? ♥ ♥ ♥ ____
3) ● ● ● ■ ■ How many?
4) O O O O O O O O   ____  How many circles?
5) Draw 4 triangles.
6) 2 + 3 = ___   4 + 4 = ___   10 - 6 = ____
7) 5 + ___ = 9
8) Count the ducks in the picture. ____
";

const WORDS: &str = "Title: Word Fun
Level: Grade 1

Question 1: Which word rhymes with cat?  A) dog  B) hat  C) sun
Question 2: Circle the word that starts with b:   ball   sun   cat
Question 3: Underline all the words that end with t. (cat / dog / hat / pig)
Question 4: The sky is (blue / loud).
Question 5: Write your name. ________
Question 6: Trace the letter B. Then circle the letter that comes next: c, d, e
Question 7: Spell the name of your pet.
Answer Key: 1 B, 2 ball
";

const SCIENCE: &str = "## Animals and Plants

**1.** Is a fish an animal? (yes/no) ____
**2.** True or false: The sun is cold.
**3.** Is an elephant big or small?
**4.** Sort the animals into farm animals and pets: cow, hamster, pig
**5.** Can a rock grow?
**6.** What do plants need to grow? ____________
**7.** Look at the picture. What is the bird doing?
**8.** | day | sun |
| Mon | yes |
";

const STORIES: &str = "Name ______   Date ______

Read the story.
\"Mia has a small brown dog. His name is Bo. Bo likes to dig.\"

1. What is the name of the dog?
2. What color is Bo?
   ( ) brown
   ( ) white
   ( ) black
3. Mia has 3 red balls and 2 blue balls. How many balls does she have in all? ___
4. There are 8 birds. 3 birds fly away. How many birds are left? ___
5. Tom is 6 years old. He has 2 cats. How many pets does he have in all? ___
6. Ana has 5 cups. Leo has 3 cups. How many more cups does Ana have? ___
7. Each box has 2 pens. There are 4 boxes. How many pens in all? ___
";

const UNNUMBERED: &str = "Homework for Monday

Circle the fruits:
- apple
- chair
- pear

How many legs does a dog have?

Color the big bear brown.

Tell someone about your favorite day.
";

const RESTARTED: &str = "Part A: Counting
1. Count the frogs (frog, frog, frog, frog) ___
   2 frogs hop away. How many frogs are left? ___
2. 23 + 14 = ___
3. 60 + 70 = ___
Part B: Colors
1. What color is grass?
2. Circle the biggest number: 4 9 7
3. How many apples are there? (apple, pear, apple)
4.
";

const UNKNOWN: &str = "paper (I could not turn this into something to tap. Press Change to write it yourself, or do it on paper.)";
const PAPER: &str = "paper (For a pencil, crayons or scissors. Please do it on paper.)";

/// Compares a worksheet with one expected line per question.
fn reads_as(text: &str, expected: &[String]) {
    let got = outline(&read_worksheet(text));
    for (got, expected) in got.iter().zip(expected) {
        assert_eq!(got, expected);
    }
    assert_eq!(got.len(), expected.len(), "{got:#?}");
}

fn card(text: &str) -> Card {
    read_worksheet(text).cards.swap_remove(0)
}

#[test]
fn example_01_becomes_seven_questions_to_tap() {
    let sheet = read_worksheet(EXAMPLE_01);
    let kinds: Vec<String> = outline(&sheet)
        .iter()
        .map(|l| l.split(" :: ").next().unwrap_or_default().to_owned())
        .collect();
    let sort = |id: &str| format!("{id} one [Living|Non-Living]");
    assert_eq!(
        kinds,
        [
            "1a number 10 = 7".to_owned(),
            "1b number 10 = 10".into(),
            "2 some [mouse|moon|rock|monkey|apple|mitten]".into(),
            sort("3a"),
            sort("3b"),
            sort("3c"),
            sort("3d"),
        ]
    );
    let apples = sheet.cards[0].picture.as_ref().expect("seven apples");
    assert_eq!((apples.total(), sheet.cards[0].answer), (7, Some(7)));
    assert!(homeworky::figures::render(&apples.spec()).is_ok());
    // The choices are read out, and so few words that a child can keep them in mind.
    assert!(
        sheet.cards[3].say.contains("Living"),
        "{}",
        sheet.cards[3].say
    );
    assert!(
        sheet
            .cards
            .iter()
            // This one says the question before it as well.
            .filter(|c| !c.show.contains("If we add"))
            .all(|c| c.show.split_whitespace().count() <= 14)
    );
}

#[test]
fn rows_of_shapes_and_sums_are_counted() {
    reads_as(
        SHAPES,
        &[
            "1 number 10 = 5 :: Count. star[5]-0".into(),
            "2 number 10 = 3 :: How many hearts? heart[3]-0".into(),
            // Two kinds of shape in one row: which ones to count is not said.
            format!("3 {UNKNOWN} :: \u{25cf} \u{25cf} \u{25cf} \u{25a0} \u{25a0} How many?"),
            "4 number 10 = 8 :: How many circles? circle[8]-0".into(),
            format!("5 {PAPER} :: Draw 4 triangles."),
            "6a number 10 = 5 :: 2 + 3 = ? circle[2, 3]-0 frame".into(),
            "6b number 10 = 8 :: 4 + 4 = ? circle[4, 4]-0 frame".into(),
            "6c number 10 = 4 :: 10 - 6 = ? circle[10]-6".into(),
            "7 number 10 = 4 :: 5 + ? = 9".into(),
            format!("8 {UNKNOWN} :: Count the ducks in the picture. ___"),
        ],
    );
}

#[test]
fn choices_in_any_layout_are_found_and_the_answer_key_is_not_shown() {
    reads_as(
        WORDS,
        &[
            "1 one [dog|hat|sun] :: Which word rhymes with cat?".into(),
            "2 one [ball|sun|cat] :: Tap the word that starts with b.".into(),
            "3 some [cat|dog|hat|pig] :: Tap all the words that end with t.".into(),
            "4 one [blue|loud] :: The sky is ...".into(),
            format!("5 {UNKNOWN} :: Write your name. ___"),
            // The second half may need the first, so both stay together.
            format!(
                "6 {PAPER} :: Trace the letter B. Then circle the letter that comes next: c, d, e"
            ),
            format!("7 {UNKNOWN} :: Spell the name of your pet."),
        ],
    );
    let sheet = read_worksheet(WORDS);
    let noted = sheet
        .notes
        .iter()
        .any(|n| n.contains("Answer Key: 1 B, 2 ball"));
    assert!(noted, "{:?}", sheet.notes);
}

#[test]
fn yes_or_no_true_or_false_and_sorting() {
    let place =
        |id: &str, item: &str| format!("{id} one [farm animals|pets] :: {item}. Where does it go?");
    reads_as(
        SCIENCE,
        &[
            "1 one [Yes|No] :: Is a fish an animal?".into(),
            "2 one [True|False] :: The sun is cold.".into(),
            "3 one [big|small] :: Is an elephant big or small?".into(),
            place("4a", "Cow"),
            place("4b", "Hamster"),
            place("4c", "Pig"),
            "5 one [Yes|No] :: Can a rock grow?".into(),
            "6 say :: What do plants need to grow?".into(),
            format!("7 {UNKNOWN} :: Look at the picture. What is the bird doing?"),
            "8 paper (I cannot ask about a table. Please do it together.) :: | day | sun |\n| Mon | yes |".into(),
        ],
    );
}

#[test]
fn only_plain_number_stories_are_worked_out() {
    let asks = |id: &str, rest: &str| format!("{id} number 99 = - :: {rest}");
    reads_as(
        STORIES,
        &[
            "1 say :: What is the name of the dog?".into(),
            "2 one [brown|white|black] :: What color is Bo?".into(),
            "3 number 10 = 5 :: Mia has 3 red balls and 2 blue balls. How many balls does she have in all? circle[3, 2]-0".into(),
            "4 number 10 = 5 :: There are 8 birds. 3 birds fly away. How many birds are left? circle[8]-3".into(),
            asks("5", "Tom is 6 years old. He has 2 cats. How many pets does he have in all?"),
            // A comparison and a multiplication: no answer is claimed.
            asks("6", "Ana has 5 cups. Leo has 3 cups. How many more cups does Ana have?"),
            asks("7", "Each box has 2 pens. There are 4 boxes. How many pens in all?"),
        ],
    );
    let sheet = read_worksheet(STORIES);
    for card in &sheet.cards[..2] {
        let story = card
            .story
            .as_deref()
            .expect("the story stays with its questions");
        assert!(story.contains("Bo likes to dig"), "{story}");
    }
}

#[test]
fn a_page_without_numbers_still_has_single_questions() {
    assert_eq!(
        outline(&read_worksheet(UNNUMBERED)),
        [
            "1 some [apple|chair|pear] :: Tap the fruits.".to_owned(),
            "2 number 99 = - :: How many legs does a dog have?".into(),
            format!("3 {PAPER} :: Color the big bear brown."),
            "4 say :: Tell someone about your favorite day.".into(),
        ],
    );
}

#[test]
fn numbers_that_start_again_keep_their_own_names() {
    let sheet = read_worksheet(RESTARTED);
    reads_as(
        RESTARTED,
        &[
            "1a number 10 = 4 :: Count the frogs. Each dot is one frog. circle[4]-0".into(),
            "1b number 10 = 2 :: Count the frogs. 2 frogs hop away. How many frogs are left? circle[4]-2".into(),
            "2 number 99 = 37 :: 23 + 14 = ?".into(),
            "3 paper (The numbers are too big to tap. Please do it on paper.) :: 60 + 70 = ___"
                .into(),
            "1 say :: What color is grass?".into(),
            "2-2 one [4|9|7] :: Tap the biggest number.".into(),
            format!("3-2 {UNKNOWN} :: How many apples are there? (apple, pear, apple)"),
            "4 paper (There are no words here, so it is probably a picture. Please do it together.) :: Question 4".into(),
        ],
    );
    let mut ids: Vec<&str> = sheet.cards.iter().map(|c| c.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), sheet.cards.len());
}

/// Questions that an earlier reader got wrong, with the sign of what it left out.
#[test]
fn what_a_rule_does_not_account_for_goes_to_the_grown_up() {
    for text in [
        "How many points does a star have? \u{2605}",
        "How many sides does this shape have? \u{25b2}",
        "How many cents is this? 5\u{a2}",
        "How many more to make 10? \u{25cf}\u{25cf}\u{25cf}\u{25cf}\u{25cf}\u{25cf}\u{25cf}",
        "Cross out 2. How many are left? \u{2605}\u{2605}\u{2605}\u{2605}\u{2605}",
        "\u{2605} How many?",
        "How many triangles do you see? \u{2605}\u{2605}\u{2605}",
        "How many legs are there? \u{1f431}\u{1f431}",
        "\u{25a0}\u{25a0}\u{25a1} How many squares?",
        "5 + 2 = ___ + 3",
        "4 + 4 = ___ - 1",
        "1 + 2 + 3 = ___",
        "3 + 4 = 7 + ___",
        "1/2 + 1/2 = ___",
        "2 x 3 + 1 = ___",
        "How many minutes are in an hour?",
        "How many cents are 3 dimes?",
        "How many wheels do 30 cars with 4 wheels have?",
        "Do we eat breakfast at 8:00 in the morning or 8:00 at night?",
        "School starts at 9:00. It ends at 3:00. How long is school?",
        "Put the words in order: cat / the / ran",
        "Underline the sight words: the and cat",
        "Circle the sad face: \u{1f600} \u{1f622}",
        "Fill in the letter: c_t",
        "Write the word: cat, dog",
        "What time is it?",
        "What is missing? 1, 2, 4",
        "What color is it?",
    ] {
        let sheet = read_worksheet(&format!("1. {text} ___"));
        assert_eq!(offered(&sheet).count(), 0, "{text}: {:#?}", sheet.cards);
        assert!(sheet.cards.iter().all(|c| c.answer.is_none()));
    }
    // A word above the questions can change them all.
    for above in [
        "Circle the word that does NOT belong.",
        "Use the chart to answer.",
        "Cross out 2 in each row. Count the rest.",
    ] {
        let sheet = read_worksheet(&format!(
            "{above}\n\n1. Which is a pet? (cat, hat)\n2. \u{2605}\u{2605}\u{2605} ___\n"
        ));
        assert_eq!(offered(&sheet).count(), 0, "{above}");
    }
}

#[test]
fn stories_get_a_number_only_when_it_is_certain() {
    let known = |text: &str| {
        let sheet = read_worksheet(&format!("1. {text} ___"));
        sheet.cards[0].answer
    };
    for (text, n) in [
        (
            "Mom has 5 apples. She buys 3 more apples. How many apples does she have now?",
            8,
        ),
        (
            "Ana has 2 cats. Leo has 3 cats. How many cats do they have in all?",
            5,
        ),
        (
            "There are 4 ducks in the pond. 2 more ducks come. How many ducks are there now?",
            6,
        ),
        (
            "Ben had 9 grapes. He ate 4 grapes. How many grapes does he have left?",
            5,
        ),
        (
            "Eva had seven pens. She gave 2 to her brother. How many pens does she have left?",
            5,
        ),
    ] {
        assert_eq!(known(text), Some(n), "{text}");
    }
    for text in [
        "Mom has 5 apples. 3 apples are red. How many apples does Mom have in all?",
        "Mom has 5 apples. Each has 2 apples. How many apples are there in all?",
        "Ana has 5 cats. Leo has 3 cats. How many cats does Ana have?",
        "There are 8 birds. 3 birds sing. How many birds are left?",
        "Tom has 3 balls and 2 dolls. How many balls does he have in all?",
        "Each child has 2 pens and 3 pens. How many pens does each child have in all?",
    ] {
        assert_eq!(known(text), None, "{text}");
    }
}

#[test]
fn a_right_answer_can_always_be_tapped() {
    for text in ALL_SHEETS {
        for card in offered(&read_worksheet(text)) {
            if let Task::Number { highest } = card.task {
                // Without a number of our own there are always tens and ones.
                assert!(
                    card.answer.map_or(highest == 99, |n| n <= highest),
                    "{card:?}"
                );
            }
        }
    }
    let crayons = card("1. A box has 3 rows. Each row has 9 crayons. How many crayons are there?");
    assert_eq!(crayons.task, Task::Number { highest: 99 });
}

#[test]
fn several_choices_are_allowed_only_when_the_words_ask_for_several() {
    for (text, many) in [
        ("Circle the even numbers: 1 2 3 4", true),
        ("Circle the two words that rhyme: cat, hat, dog", true),
        ("Which words rhyme with cat? (hat, dog, bat)", true),
        ("Circle the biggest number: 4 9 7", false),
        ("Circle the word that rhymes with cat: hat, dog", false),
        ("Which animal can fly? (cow, bird)", false),
    ] {
        let Task::Choose { many: got, .. } = card(&format!("1. {text}")).task else {
            panic!("{text}");
        };
        assert_eq!(got, many, "{text}");
    }
}

const COLUMNS: &str = "Math Facts    Name: ____________   Score: ____ / 8

Add or subtract.

1. 3 + 4 = ___    5. 5 + 2 = ___
2. 8 - 3 = ___    6. 9 - 4 = ___
3. 3 + 4 = ___    Name: ____
4) 1 + 1 = ___\t7) 2 + 2 = ___
8. 6 + 1 =     2 + 5 =     Date: ___

Scoring is on the back.

Tell a friend: what is your *best* _fact_?
The star \u{2605} means extra work.
9. How many stars? \u{2605} \u{2605} \u{2605}   Is the sun hot? yes / no
";

const ALL_SHEETS: [&str; 9] = [
    EXAMPLE_01, SHAPES, WORDS, SCIENCE, STORIES, UNNUMBERED, RESTARTED, COLUMNS, LATE_KEY,
];

/// An answer key in the middle does not hide the questions after it.
const LATE_KEY: &str = "Answer key: see page 4.
1. Is a cat an animal? yes / no
Rubric: 1 point each
2. 2 + 2 = ___
";

/// Words, numbers and drawn signs, without the marks of a list and single letters.
fn pieces(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 1 || w.chars().all(|c| c.is_ascii_digit()))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .map(|w| match w.strip_prefix('q') {
            // "Q3." is question 3.
            Some(n) if n.parse::<u32>().is_ok() => n.to_owned(),
            _ => w,
        })
        .collect();
    out.extend(
        text.chars()
            // An empty box is the mark of a choice.
            .filter(|c| *c != '\u{2610}')
            .filter(|c| matches!(c, '\u{2600}'..='\u{27ff}' | '\u{2b00}'..='\u{2bff}' | '\u{1f300}'..='\u{1faff}' | '\u{25a0}'..='\u{25ff}'))
            .map(String::from),
    );
    out
}

/// What is on the page and in no question, story or note.
fn lost(text: &str) -> Vec<String> {
    let sheet = read_worksheet(text);
    let mut kept = String::new();
    for card in &sheet.cards {
        let number = card.id.trim_end_matches(char::is_alphabetic).to_owned();
        for part in [
            &number,
            &card.source,
            card.story.as_ref().unwrap_or(&String::new()),
        ] {
            kept.push_str(part);
            kept.push('\n');
        }
    }
    kept.push_str(&sheet.notes.join("\n"));
    let mut last = None;
    for card in &sheet.cards {
        // A direction counts once, however many questions it stands above.
        let here = Some((&card.above, &card.story));
        if last != here {
            kept.push('\n');
            kept.push_str(&card.above);
        }
        last = here;
    }
    let mut kept = pieces(&kept);
    text.lines()
        // An empty circle before a word is the mark of a choice.
        .map(|line| match line.find(char::is_alphabetic) {
            Some(_) => line.replace('\u{25cb}', ""),
            None => line.to_owned(),
        })
        // The app shows a story under its own word "Story:".
        .map(|line| {
            line.strip_prefix("Story:")
                .map_or(line.clone(), str::to_owned)
        })
        .flat_map(|line| pieces(&line))
        // Places for a name or a date, and "Question" before a number.
        .filter(|w| {
            !matches!(
                w.as_str(),
                "name"
                    | "nombre"
                    | "class"
                    | "date"
                    | "fecha"
                    | "question"
                    | "score"
                    | "parent"
                    | "signature"
            )
        })
        .filter(|w| {
            let at = kept.iter().position(|k| k == w);
            at.map(|at| kept.swap_remove(at)).is_none()
        })
        .collect()
}

#[test]
fn nothing_on_the_page_is_lost() {
    for text in ALL_SHEETS {
        // The place for a score has the number of points.
        let text = text.replace("____ / 8", "____");
        assert_eq!(
            lost(&text),
            Vec::<String>::new(),
            "{text}\n{:#?}",
            outline(&read_worksheet(&text))
        );
    }
    let sheet = read_worksheet(COLUMNS);
    let known: Vec<(&str, Option<u32>)> = sheet
        .cards
        .iter()
        .take(9)
        .map(|c| (c.id.as_str(), c.answer))
        .collect();
    assert_eq!(
        known,
        [
            ("1", Some(7)),
            ("5", Some(7)),
            ("2", Some(5)),
            ("6", Some(5)),
            ("3", Some(7)),
            ("4", Some(2)),
            ("7", Some(4)),
            ("8a", Some(7)),
            ("8b", Some(7)),
        ]
    );
}

/// Worksheets in the styles teachers use, as `(name, text)`. The ones with a letter in front
/// come from independent checks: `a` and `s` are mostly ordinary, `p`, `q` and `r` are made to
/// mislead.
fn sheets() -> Vec<(String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/early_sheets");
    let mut out: Vec<(String, String)> = fs::read_dir(dir)
        .expect("sheets")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "txt"))
        .map(|path| {
            let name = path.file_stem().expect("name").to_string_lossy().into();
            let text = fs::read_to_string(&path).expect("text");
            (name, text.replace("\r\n", "\n"))
        })
        .collect();
    out.sort();
    assert_eq!(out.len(), 137);
    out
}

/// What each worksheet becomes, read through by a person. A line that changes here must be read
/// again. `-` goes to the child without a check, `?` after one press, and `x` is kept for the
/// grown-up with the reason.
#[test]
fn worksheets_read_as_they_were_checked() {
    let checked = include_str!("early_sheets/for-the-child.snap").replace("\r\n", "\n");
    let mut got = String::from("# What each worksheet becomes\n");
    for (name, text) in sheets() {
        let sheet = read_worksheet(&text);
        let mut lines = vec![format!("\n## {name}\n")];
        for card in &sheet.cards {
            let mark = match &card.stand {
                Stand::Ready => "-",
                Stand::Check => "?",
                Stand::Kept(_) => "x",
            };
            let line = format!("{mark} {}", outline_of(card).replace('\n', " / "));
            let story = card.story.as_ref().map_or_default(|s| {
                let length = s.chars().count();
                format!(" {{story of {length}}}")
            });
            lines.push(line + &story);
        }
        got.push_str(&lines.join("\n"));
        got.push('\n');
        // A place for the number of the child, next to the name.
        let text = text.replace("   Number ____", "");
        assert_eq!(lost(&text), Vec::<String>::new(), "{name}");
        for card in offered(&sheet) {
            if let Task::Number { highest } = card.task {
                assert!(card.answer.map_or(highest == 99, |n| n <= highest));
            }
            assert!(
                !card.say.contains(['*', '_', '/', '(', '"']),
                "{}",
                card.say
            );
        }
    }
    if let Some(path) = std::env::var_os("HOMEWORKY_WRITE_SHEETS") {
        fs::write(path, &got).expect("write");
    }
    for (got, checked) in got.lines().zip(checked.lines()) {
        assert_eq!(got, checked);
    }
    assert_eq!(got.lines().count(), checked.lines().count());
}

#[test]
fn the_voice_gets_words_and_no_marks() {
    for text in ALL_SHEETS {
        for card in offered(&read_worksheet(text)) {
            assert_ne!(card.say, "");
            let plain = |c: char| c.is_alphanumeric() || " .,?!:;'-+=".contains(c);
            assert!(card.say.chars().all(plain), "{}", card.say);
        }
    }
    let gap = card("1. The cat sat on the ___. (mat, sun)");
    assert_eq!(gap.say, "The cat sat on the blank. mat, or sun?");
    assert_eq!(
        aloud("\u{2022} A *big* _ant_ \u{1f41c} [ ] cat/dog - well-known & 5%"),
        "A big ant cat,dog well-known and 5 percent"
    );
}

#[test]
fn a_sheet_in_another_language_goes_to_the_grown_up() {
    let sheet = read_worksheet(
        "1. Cuenta las manzanas y escribe el n\u{fa}mero: ___\n2. \u{bf}De qu\u{e9} color es el sol?\n",
    );
    assert_eq!(sheet.cards.len(), 2);
    assert_eq!(offered(&sheet).count(), 0);
}

#[test]
fn strange_and_huge_input_is_bounded() {
    let long = "1. Count (".to_owned() + &"apple, ".repeat(50_000) + ") ___";
    let many: Vec<String> = (0..5_000).map(|n| format!("{n}. Is it red? ___")).collect();
    let many = many.join("\n");
    let nested = "(".repeat(20_000);
    let marks = "1. *a _b_ ".repeat(6_000);
    let names = "name: ___ ".repeat(6_000);
    let words = "1. How many ".to_owned() + &"cats and dogs ".repeat(4_000) + "are there?";
    let started = std::time::Instant::now();
    for text in [
        "",
        "\n\n\n",
        "1.",
        "___",
        "(((",
        "1. 99999999999999999999 + 1 = ___",
        "\u{200b}\u{feff}",
        "1. \u{1F34E}",
        &long,
        &many,
        &nested,
        &marks,
        &names,
        &words,
    ] {
        let sheet = read_worksheet(text);
        assert!(sheet.cards.len() <= 60, "{}", sheet.cards.len());
        for card in &sheet.cards {
            let waits = card.task == Task::Paper;
            assert!(waits || card.show.chars().count() < 2_000);
            if let Some(picture) = &card.picture {
                assert!(homeworky::figures::render(&picture.spec()).is_ok());
            }
        }
    }
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
}

#[test]
fn spoken_numbers_are_matched_or_refused() {
    let count = card("1. Count the apples (apple, apple, apple, apple, apple, apple, apple) ___");
    for said in [
        "seven",
        "7",
        "Seven!",
        "there are seven apples",
        "one two three four five six seven",
        "um, 7.",
    ] {
        assert_eq!(understand(&count, said), Some(Answer::Number(7)), "{said}");
    }
    assert_eq!(
        understand(&count, "for"),
        Some(Answer::Number(4)),
        "sounds like four"
    );
    for said in [
        "",
        "banana",
        "not seven",
        "six or seven",
        "seventy",
        "one two four",
        "that one",
        "the one",
        "wait one second",
        "one more time",
        "it can't be seven",
        "I don't want to do seven",
        "seven dogs",
    ] {
        assert_eq!(understand(&count, said), None, "{said}");
    }
    assert_eq!(understand(&count, "one"), Some(Answer::Number(1)));
}

#[test]
fn spoken_choices_are_matched_or_refused() {
    let chosen = |items: &[&str]| Some(Answer::Chosen(items.iter().map(|&s| s.into()).collect()));
    let words = card("1. Circle the words that start with /m/: (mouse, moon, rock) ___");
    assert_eq!(understand(&words, "the moon"), chosen(&["moon"]));
    assert_eq!(
        understand(&words, "mouse and moon"),
        chosen(&["mouse", "moon"])
    );
    for said in [
        "the spoon",
        "anything but the rock",
        "not the rock",
        "the moon is funny",
    ] {
        assert_eq!(understand(&words, said), None, "{said}");
    }
    let animal = card("1. Which one can fly? (a bird, a cat)");
    for said in ["bird", "a bird", "the bird", "um, it is a bird"] {
        assert_eq!(understand(&animal, said), chosen(&["a bird"]), "{said}");
    }
    let sort = card("1. Sort each item into `Living` or `Non-Living`:\n - Dog: ___\n - Rock: ___");
    assert_eq!(understand(&sort, "living"), chosen(&["Living"]));
    for said in ["non living", "nonliving", "not living"] {
        assert_eq!(understand(&sort, said), chosen(&["Non-Living"]), "{said}");
    }
    let ask = card("1. Is a fish an animal? (yes/no)");
    assert_eq!(understand(&ask, "yeah"), chosen(&["Yes"]));
    for said in [
        "no",
        "No, it isn't.",
        "nope",
        "I don't think so",
        "it is not",
    ] {
        assert_eq!(understand(&ask, said), chosen(&["No"]), "{said}");
    }
    for said in [
        "yes no",
        "I don't know",
        "Stop it no Max down",
        "don't",
        "yes it isn't",
        "okay wait",
    ] {
        assert_eq!(understand(&ask, said), None, "{said}");
    }
    let say = card("1. What do plants need to grow? ____");
    assert_eq!(understand(&say, " sun "), Some(Answer::Said("sun".into())));
}

#[test]
fn counting_together_is_offered_only_for_numbers_this_code_knows() {
    let known = card("1. Count the apples (apple, apple, apple) ___");
    assert!(known.count_together(&Answer::Number(4)));
    assert!(!known.count_together(&Answer::Number(3)));
    assert!(!known.count_together(&Answer::Skipped));
    let unknown = card("1. How many legs does a dog have? ___");
    assert!(!unknown.count_together(&Answer::Number(5)));
    // The sentence after an answer never says whether it is right.
    assert_eq!(known.thanks(&Answer::Number(4)), "Thank you. You chose 4.");
    assert_eq!(known.thanks(&Answer::Number(3)), "Thank you. You chose 3.");
}

struct Job {
    root: PathBuf,
    intake: IntakeResult,
}

impl Job {
    fn new(level: EducationLevel, text: &str) -> Self {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("homeworky-early-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let data = DataDir::new(&root);
        let profile = Profile {
            id: "sam".into(),
            name: "Sam".into(),
            level,
            ..Profile::default()
        };
        ProfileStore::new(&data).save(&profile).expect("save");
        let paste = |label: &str, content: &str| IntakeSource::PastedText {
            label: label.into(),
            content: content.into(),
        };
        let intake = run_intake(
            &data,
            &profile,
            &IntakeRequest {
                job_id: "sheet".into(),
                sources: vec![
                    paste("sheet.txt", text),
                    IntakeSource::PriorExampleText {
                        label: "old.txt".into(),
                        content: "1. Count the cats (cat, cat) ___".into(),
                    },
                ],
                explicit_date: None,
                level_override: None,
                today: CivilDate {
                    year: 2027,
                    month: 1,
                    day: 1,
                },
            },
        )
        .expect("intake");
        Self { root, intake }
    }

    fn quiz(&self) -> homeworky::quiz::QuizBank {
        let (reqs, bind) = self.read();
        generate_quiz_bank("sheet", &reqs, &bind, &[], "## Work\nDone.", FunTone::Chill)
    }

    fn read(&self) -> (Requirements, ProfileBind) {
        let layout = &self.intake.layout;
        (
            Requirements::read_from_file(&layout.requirements_path()).expect("requirements"),
            ProfileBind::read_from_job(layout).expect("bind"),
        )
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn answers_are_kept_apart_from_the_draft_and_never_written_over() {
    let job = Job::new(EducationLevel::Grade(1), EXAMPLE_01);
    let layout = &job.intake.layout;
    let text = assignment_text(layout);
    assert!(text.contains("Counting Apples"));
    assert!(!text.contains("Count the cats"), "not the earlier example");
    let sheet = read_worksheet(&text);
    let (count, more) = (&sheet.cards[0], &sheet.cards[1]);
    fs::create_dir_all(layout.output_dir()).expect("output");
    let draft = layout.output_dir().join("deliverable.md");
    fs::write(&draft, "the draft").expect("draft");

    let mut work = ChildWork::open(layout).expect("open");
    assert!(!work.path().exists(), "nothing is written before an answer");
    work.set_answer(count, Answer::Number(6)).expect("save");
    work.set_answer(count, Answer::Number(7)).expect("save");
    work.set_answer(count, Answer::Skipped).expect("save");
    work.set_answer(more, Answer::Skipped).expect("save");
    work.set_grown_up(count, " She used her <fingers>. ")
        .expect("save");

    let again = ChildWork::open(layout).expect("open again");
    assert_eq!(again, work, "the file says the same");
    let entry = again.entry(count).expect("entry");
    assert_eq!(
        entry.answer,
        Some(Answer::Number(7)),
        "a skip takes nothing away"
    );
    assert_eq!(entry.earlier, [Answer::Number(6)]);
    assert_eq!(entry.grown_up.as_deref(), Some("She used her <fingers>."));
    assert_eq!(again.answer(more), Some(&Answer::Skipped));
    assert_eq!(fs::read_to_string(&draft).expect("draft"), "the draft");

    // Another question under the same number does not get this answer.
    let other = card("1a. Count the dogs (dog, dog) ___");
    assert!(
        again
            .entry(&Card {
                id: "1a".into(),
                ..other
            })
            .is_none()
    );

    let page = again.write_page(&sheet, "Sam & <Co>").expect("page");
    let html = fs::read_to_string(&page).expect("html");
    for part in [
        "Sam &amp; &lt;Co&gt;",
        "&lt;fingers&gt;",
        "<div class=\"a\">7</div>",
        "Skipped",
    ] {
        assert!(html.contains(part), "{part} is missing in {html}");
    }
    assert!(!html.contains("<fingers>"));
    assert_eq!(again.write_page(&sheet, "Sam & <Co>").expect("same"), page);
    work.set_answer(count, Answer::Number(8)).expect("save");
    let newer = work.write_page(&sheet, "Sam & <Co>").expect("page");
    assert_ne!(newer, page);
    assert_eq!(
        fs::read_to_string(&page).expect("html"),
        html,
        "the first page stays"
    );
}

#[test]
fn two_open_windows_keep_the_answers_of_both() {
    let job = Job::new(EducationLevel::Grade(1), EXAMPLE_01);
    let layout = &job.intake.layout;
    let sheet = read_worksheet(EXAMPLE_01);
    let (first, second, third) = (&sheet.cards[0], &sheet.cards[1], &sheet.cards[3]);
    let mut one = ChildWork::open(layout).expect("open");
    let mut two = ChildWork::open(layout).expect("open");
    one.set_answer(first, Answer::Number(6)).expect("save");
    two.set_answer(second, Answer::Number(10)).expect("save");
    two.set_answer(first, Answer::Number(7)).expect("save");
    one.set_grown_up(first, "From window one").expect("save");
    two.set_grown_up(first, "From window two").expect("save");
    let now = ChildWork::open(layout).expect("open");
    let entry = now.entry(first).expect("entry");
    assert_eq!(entry.answer, Some(Answer::Number(7)), "the later one");
    assert_eq!(entry.earlier, [Answer::Number(6)]);
    assert_eq!(
        entry.grown_up.as_deref(),
        Some("From window one\nFrom window two")
    );
    assert_eq!(now.answer(second), Some(&Answer::Number(10)));

    // At the same moment, many times.
    let threads: Vec<_> = [first.clone(), third.clone()]
        .into_iter()
        .map(|card| {
            let layout = layout.clone();
            std::thread::spawn(move || {
                let mut work = ChildWork::open(&layout).expect("open");
                for n in 0..12 {
                    let text = format!("{} {n}", card.id);
                    work.set_answer(&card, Answer::Said(text)).expect("save");
                    // A child does not answer again at once.
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().expect("thread");
    }
    let end = ChildWork::open(layout).expect("open");
    assert_eq!(end.entry(first).expect("entry").earlier.len(), 13);
    assert_eq!(end.entry(third).expect("entry").earlier.len(), 11);
}

#[test]
fn a_window_waits_while_another_one_saves() {
    let job = Job::new(EducationLevel::Grade(1), EXAMPLE_01);
    let mut work = ChildWork::open(&job.intake.layout).expect("open");
    let sum = card("1. 2 + 2 = ___");
    work.set_answer(&sum, Answer::Number(3)).expect("save");
    let lock = job.intake.layout.work_dir().join("child-answers.lock");
    let other = fs::File::options().write(true).open(lock).expect("open");
    other.lock().expect("lock");
    let let_go = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(400));
        drop(other);
    });
    let started = std::time::Instant::now();
    work.set_answer(&sum, Answer::Number(4)).expect("save");
    assert!(started.elapsed() >= std::time::Duration::from_millis(300));
    let_go.join().expect("thread");
}

#[test]
fn no_earlier_answer_is_dropped() {
    let job = Job::new(EducationLevel::Grade(1), EXAMPLE_01);
    let mut work = ChildWork::open(&job.intake.layout).expect("open");
    let sum = card("1. 2 + 2 = ___");
    for n in 0..30 {
        work.set_answer(&sum, Answer::Number(n)).expect("save");
    }
    let again = ChildWork::open(&job.intake.layout).expect("open");
    let earlier: Vec<Answer> = (0..29).map(Answer::Number).collect();
    assert_eq!(again.entry(&sum).expect("entry").earlier, earlier);
}

#[test]
fn answers_stay_in_sight_when_the_worksheet_changes() {
    let job = Job::new(EducationLevel::Grade(1), EXAMPLE_01);
    let mut work = ChildWork::open(&job.intake.layout).expect("open");
    let old = read_worksheet("1. Count the cats (cat, cat) ___\n2. 2 + 2 = ___");
    work.set_answer(&old.cards[0], Answer::Number(2))
        .expect("save");
    work.set_answer(&old.cards[1], Answer::Number(4))
        .expect("save");
    assert_eq!(work.left_over(&old).len(), 0);
    let new = read_worksheet("1. Count the cats (cat, cat, cat) ___\n2. 2 + 2 = ___");
    let left = work.left_over(&new);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].answer, Some(Answer::Number(2)));
    let html = fs::read_to_string(work.write_page(&new, "Sam").expect("page")).expect("html");
    let (now, before) = html
        .split_once("From before the worksheet changed")
        .expect("a part for earlier answers");
    assert!(now.contains("Not answered yet"));
    assert!(before.contains("(cat, cat)") && before.contains("<div class=\"a\">2</div>"));
}

#[test]
fn unconfirmed_words_are_kept_but_take_no_place() {
    let job = Job::new(EducationLevel::Grade(1), EXAMPLE_01);
    let mut work = ChildWork::open(&job.intake.layout).expect("open");
    let card = card("1. What do cats eat?");
    let heard = Answer::Heard("fish".into());
    work.set_answer(&card, heard.clone()).expect("save");
    let again = ChildWork::open(&job.intake.layout).expect("open");
    assert_eq!(again.answer(&card), Some(&heard));
    assert!(heard.words().contains("not confirmed"));
    work.set_answer(&card, Answer::Said("fish".into()))
        .expect("save");
    let other = Answer::Heard("dish".into());
    work.set_answer(&card, other.clone()).expect("save");
    let entry = work.entry(&card).expect("entry");
    assert_eq!(entry.answer, Some(Answer::Said("fish".into())));
    assert_eq!(entry.earlier, [other]);
}

#[test]
fn an_answer_file_that_cannot_be_read_is_left_alone() {
    let job = Job::new(EducationLevel::Grade(1), EXAMPLE_01);
    let layout = &job.intake.layout;
    fs::create_dir_all(layout.output_dir()).expect("output");
    let broken = layout.output_dir().join("child-answers.json");
    for raw in ["{ half a file", "{\"schema_version\": 9, \"answers\": []}"] {
        fs::write(&broken, raw).expect("write");
        let mut work = ChildWork::open(layout).expect("open");
        assert!(work.path().ends_with("child-answers-2.json"));
        let sheet = read_worksheet(EXAMPLE_01);
        work.set_answer(
            &sheet.cards[2],
            Answer::Chosen(vec!["mouse".into(), "moon".into()]),
        )
        .expect("save");
        assert_eq!(fs::read_to_string(&broken).expect("read"), raw);
    }
}

#[test]
fn an_answer_that_cannot_be_saved_is_not_shown_as_saved() {
    let job = Job::new(EducationLevel::Grade(1), EXAMPLE_01);
    let layout = &job.intake.layout;
    let sheet = read_worksheet(EXAMPLE_01);
    let mut work = ChildWork::open(layout).expect("open");
    let _ = fs::remove_dir_all(layout.output_dir());
    fs::create_dir_all(layout.output_dir().parent().expect("parent")).expect("parent");
    fs::write(layout.output_dir(), "a file where the folder should be").expect("block");
    let err = work
        .set_answer(&sheet.cards[0], Answer::Number(7))
        .expect_err("refused");
    assert!(err.to_string().contains("output folder"), "{err}");
    assert_eq!(work.answer(&sheet.cards[0]), None);
}

#[test]
fn levels_name_one_school_grade_or_none() {
    let custom = |s: &str| EducationLevel::Custom(s.into());
    for (level, grade) in [
        (EducationLevel::Grade(0), Some(0)),
        (EducationLevel::Grade(2), Some(2)),
        (custom("Kindergarten"), Some(0)),
        // How a saved Kindergarten assignment names its level.
        (custom("grade-0"), Some(0)),
        (custom("1st grade"), Some(1)),
        (custom("second grader"), Some(2)),
        (custom("grade 11"), Some(11)),
        (custom("teaches 2nd grade"), None),
        (custom("grade 1 to 5"), None),
        (custom("year 2 of university"), None),
        (EducationLevel::Unspecified, None),
    ] {
        assert_eq!(school_grade(&level), grade, "{level:?}");
        assert_eq!(is_early(&level), grade.is_some_and(|g| g <= 2), "{level:?}");
    }
}

/// Words that belong to lessons years later.
const TOO_OLD: [&str; 10] = [
    "evidence-backed",
    "thesis",
    "counterargument",
    "statistic",
    "source tag",
    "solve 5t",
    "equation",
    "essay",
    "paragraph",
    "rubric",
];

fn has_algebra(text: &str) -> bool {
    text.split_whitespace().any(|w| {
        let mut chars = w.chars();
        chars.next().is_some_and(|c| c.is_ascii_digit())
            && chars
                .next()
                .is_some_and(|c| matches!(c, 'n' | 't' | 'x' | 'y'))
            && chars.next().is_none_or(|c| !c.is_alphanumeric())
    })
}

#[test]
fn quiz_questions_fit_the_level_and_the_page() {
    for grade in 0..=2 {
        let job = Job::new(EducationLevel::Grade(grade), EXAMPLE_01);
        let quiz = job.quiz();
        let all = format!("{quiz:?}").to_lowercase();
        for word in TOO_OLD {
            assert!(!all.contains(word), "grade {grade}: {word} in {all}");
        }
        assert!(!has_algebra(&all), "grade {grade}");
        assert!(
            (4..=15).contains(&quiz.questions.len()),
            "{}",
            quiz.questions.len()
        );
        assert!(
            quiz.questions
                .iter()
                .any(|q| q.expected_answer.starts_with("7 "))
        );
        assert!(
            quiz.questions
                .iter()
                .any(|q| q.prompt.contains("one more than 7"))
        );
        for (i, q) in quiz.questions.iter().enumerate() {
            assert_eq!(q.number, i + 1);
        }
    }
    for grade in 3..=5 {
        let text = "Math homework\n1. A garden is 8 feet long and 5 feet wide. Find the perimeter.\n2. Add 245 and 138.\n";
        let quiz = Job::new(EducationLevel::Grade(grade), text).quiz();
        let all = format!("{quiz:?}").to_lowercase();
        for word in TOO_OLD {
            assert!(!all.contains(word), "grade {grade}: {word} in {all}");
        }
        assert!(!has_algebra(&all), "grade {grade}");
        assert!(
            quiz.questions
                .iter()
                .any(|q| q.prompt.contains("perimeter"))
        );
        assert!(quiz.questions.len() >= 8);
    }
    let older = Job::new(EducationLevel::Grade(9), "Write an essay about recycling.").quiz();
    assert!(older.questions.len() >= homeworky::quiz::MIN_QUIZ_QUESTIONS);
}

#[test]
fn a_question_with_no_known_answer_is_never_called_right() {
    let quiz = Job::new(EducationLevel::Grade(1), "Tell a story about a dog.").quiz();
    let open = quiz
        .questions
        .iter()
        .find(|q| q.kind == QuestionKind::Apply)
        .expect("an open question");
    assert_eq!(
        grade_response(open, "the one with the apples"),
        AnswerGrade::NeedsReview
    );
}

#[test]
fn the_terminal_quiz_talks_to_a_child_in_plain_words() {
    let level = EducationLevel::Grade(1);
    let quiz = Job::new(level.clone(), "Tell a story about a dog.").quiz();
    let mut answers = std::io::Cursor::new("the one with the apples\n".repeat(20));
    let mut out = Vec::new();
    homeworky::quiz::run_interactive_quiz(&quiz, &level, None, &mut answers, &mut out)
        .expect("quiz");
    let out = String::from_utf8(out).expect("text");
    assert!(out.contains("Thank you for your answer."), "{out}");
    for word in ["interpret", "reliably", "needs_review"] {
        assert!(!out.contains(word), "{word} in {out}");
    }
}

#[test]
fn lessons_for_young_learners_have_no_algebra_or_essay_terms() {
    for (text, expect) in [
        (EXAMPLE_01, "Touch each thing once"),
        (
            "1. Circle the living things: (dog, rock) ___",
            "Listen to the whole question",
        ),
    ] {
        for grade in 0..=2 {
            let job = Job::new(EducationLevel::Grade(grade), text);
            let (reqs, bind) = job.read();
            let guide =
                generate_study_guide(&reqs, &bind, &[], "## Work\nDone.", None, FunTone::Chill);
            assert!(guide.contains(expect), "{guide}");
            let issues = lint_quick_lessons(&guide, &bind, &reqs);
            assert!(issues.is_empty(), "{issues:?}");
            let lower = guide.to_lowercase();
            for word in [
                "evidence-backed",
                "thesis",
                "counterargument",
                "equation",
                "paragraph",
            ] {
                assert!(!lower.contains(word), "grade {grade}: {word}");
            }
            assert!(!has_algebra(&lower), "grade {grade}: {guide}");
        }
    }
}

#[test]
fn stopped_speech_starts_no_program() {
    let words = [SpeechSegment {
        text: "never heard".into(),
        pause_after_ms: 60_000,
    }];
    let started = std::time::Instant::now();
    let stop = AtomicBool::new(true);
    assert!(speak_local_until(&words, LocalTtsBackend::MacOsSay, &stop).is_ok());
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}

#[cfg(unix)]
#[test]
fn a_reading_that_is_stopped_ends_its_program() {
    use homeworky::read_aloud::speak_on_stdin_until;
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let later = std::sync::Arc::clone(&stop);
    let waiter = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        later.store(true, Ordering::SeqCst);
    });
    let mut cmd = std::process::Command::new("sleep");
    cmd.arg("60");
    let started = std::time::Instant::now();
    assert!(speak_on_stdin_until(cmd, "hello", &stop).expect("speak"));
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
    waiter.join().expect("waiter");
}
#[test]
fn a_few_english_words_are_enough_and_an_essay_is_not_for_a_child() {
    reads_as(
        "1. Draw a cat.\n2. Is a cat an animal? (yes/no)\n3. What do cats eat? ____\n",
        &[
            format!("1 {PAPER} :: Draw a cat."),
            "2 one [Yes|No] :: Is a cat an animal?".into(),
            "3 say :: What do cats eat?".into(),
        ],
    );
    let essay = "Write an essay about the causes of the war. Use three sources.";
    assert_eq!(offered(&read_worksheet(essay)).count(), 0);
}

/// The worksheet as the child gets it after one press on "I Checked These".
fn after_one_press(text: &str) -> Worksheet {
    let mut checked = Checked::default();
    let sheet = proposed(text, &checked);
    for card in offered(&sheet) {
        checked.set(card, Some(Choice::Ask));
    }
    decided(&sheet, &checked)
}

#[test]
fn only_plain_sums_and_rows_to_count_need_no_look() {
    for plain in [
        "1. 3 + 4 = ___\n2. 9 - 2 = ___\n",
        "Name: ________\n\nAdd or subtract.\n\n1. 3 + 4 = ___\n2. 9 - 2 = ___\n",
        "Count. Write how many.\n\n1. \u{2605} \u{2605} \u{2605} ___\n",
    ] {
        let sheet = read_worksheet(plain);
        assert_eq!(sheet.for_child().count(), sheet.cards.len(), "{sheet:#?}");
        // Anything more on the page, and the grown-up looks at all of it.
        for more in [
            "Is the sun hot? yes / no",
            "Which one is different?",
            "What is 1 more?",
            "Draw a cat.",
            "Write one less than the answer.",
            "Spring Fun",
            "(Use the picture on the board.)",
            "Mia has 2 cats. She gets 1 more. How many cats does she have now?",
            "The fox ran. The hen hid. The pig slept.",
        ] {
            for text in [
                format!("{more}\n\n{plain}"),
                format!("{plain}\n{more}\n"),
                format!("{plain}3. {more}\n"),
                format!("{plain}{more}\n"),
            ] {
                assert_eq!(read_worksheet(&text).for_child().count(), 0, "{text}");
            }
        }
    }
}

#[test]
fn a_page_that_was_not_read_to_the_end_needs_a_look() {
    let sums = |n: usize| {
        let all: Vec<String> = (1..=n).map(|i| format!("{i}. 3 + 4 = ___")).collect();
        all.join("\n")
    };
    assert_eq!(read_worksheet(&sums(60)).for_child().count(), 60);
    let cut = read_worksheet(&sums(61));
    assert_eq!((cut.cards.len(), cut.for_child().count()), (60, 0));
}

#[test]
fn other_choices_make_another_question() {
    let from = &read_worksheet("1. Name a pet. ___\n").cards[0];
    let made = |way, options: [&str; 2]| {
        let options = options.map(str::to_owned);
        by_hand(from, "Which is a pet?", way, &options)
            .expect("made")
            .mark
    };
    let mark = made(Way::One, ["cat", "car"]);
    assert_eq!(mark, made(Way::One, ["cat", "car"]));
    assert_ne!(mark, made(Way::One, ["cat", "cup"]));
    assert_ne!(mark, made(Way::Several, ["cat", "car"]));
}

const STORM: &str = "Read the story.

Sam and his dog Max were at the park. The sky got dark. They ran home.

Circle the correct answer.

1. Where was Sam?
   A. at the park
   B. at school
2. Was the sky dark?   yes   no
3. Draw the storm.
";

#[test]
fn one_press_gives_the_child_everything_that_is_not_kept() {
    let sheet = read_worksheet(STORM);
    assert_eq!(
        sheet.for_child().count(),
        0,
        "not before the grown-up looked"
    );
    let after = after_one_press(STORM);
    let ids: Vec<&str> = after.for_child().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["1", "2"], "{:#?}", sheet.cards);
    assert_eq!(after.cards.len(), 3, "the others stay on the page");
}

#[test]
fn a_decision_and_an_answer_end_when_anything_shown_changes() {
    let job = Job::new(EducationLevel::Grade(1), STORM);
    let mut work = ChildWork::open(&job.intake.layout).expect("open");
    let sheet = proposed(STORM, work.checked());
    work.check(|c| c.set(&sheet.cards[0], Some(Choice::Ask)))
        .expect("save");
    let given = decided(&sheet, work.checked());
    let answer = Answer::Chosen(vec!["at the park".into()]);
    work.set_answer(&given.cards[0], answer.clone())
        .expect("save");
    assert_eq!(work.answer(&given.cards[0]), Some(&answer));
    for (from, to) in [
        ("The sky got dark.", "The sky got light."),
        ("Circle the correct answer.", "Circle the wrong answer."),
        ("Where was Sam?", "Where was Max?"),
        ("B. at school", "B. at home"),
        ("3. Draw the storm.", "3. Draw the storm.\n\nUse a red pen."),
    ] {
        let text = STORM.replace(from, to);
        assert_ne!(text, STORM);
        let now = decided(&proposed(&text, work.checked()), work.checked());
        assert_eq!(now.for_child().count(), 0, "{to}");
        assert_eq!(work.answer(&now.cards[0]), None, "{to}");
        assert_eq!(work.left_over(&now).len(), 1, "{to}");
    }
}

#[test]
fn the_grown_up_agrees_keeps_or_rewrites_a_question() {
    let sheet = read_worksheet(STORM);
    let set = |at: usize, choice: Choice| {
        let mut checked = Checked::default();
        checked.set(&sheet.cards[at], Some(choice));
        decided(&sheet, &checked)
    };
    assert_eq!(set(0, Choice::Ask).for_child().count(), 1);
    assert_eq!(set(0, Choice::Mine).for_child().count(), 0);
    // There is nothing to tap for a drawing, so there is nothing to agree to.
    assert_eq!(set(2, Choice::Ask).for_child().count(), 0);

    let words = |list: &[&str]| list.iter().map(|&s| s.to_owned()).collect::<Vec<_>>();
    let change = |text: &str| {
        set(
            2,
            Choice::Changed {
                text: text.into(),
                way: Way::One,
                options: words(&["rain", "", " pens "]),
            },
        )
    };
    let changed = change(" What falls in a storm? ");
    let card = changed.for_child().next().expect("a question");
    assert_eq!(card.show, "What falls in a storm?");
    assert_eq!(card.say, "What falls in a storm? rain, or pens?");
    assert_eq!((&*card.id, &*card.source), ("3", "Draw the storm."));
    // An answer to one wording is none to the next.
    let other = change("What is wet?");
    assert_ne!(card.mark, other.cards[2].mark);
    assert_ne!(card.mark, sheet.cards[2].mark);

    let plain = read_worksheet("1. 2 + 2 = ___");
    let mut checked = Checked::default();
    checked.set(&plain.cards[0], Some(Choice::Mine));
    assert_eq!(decided(&plain, &checked).for_child().count(), 0);
    checked.set(&plain.cards[0], None);
    assert_eq!(checked, Checked::default());
}

#[test]
fn what_the_grown_up_decided_is_kept_beside_the_answers() {
    let job = Job::new(EducationLevel::Grade(1), STORM);
    let layout = &job.intake.layout;
    let sheet = read_worksheet(STORM);
    let mut one = ChildWork::open(layout).expect("open");
    let mut two = ChildWork::open(layout).expect("open");
    one.check(|c| c.set(&sheet.cards[0], Some(Choice::Mine)))
        .expect("save");
    // Another window adds to it, and an answer changes nothing in it.
    two.check(|c| {
        c.set(&sheet.cards[1], Some(Choice::Ask));
        c.help = Some(Help::new(STORM, "{\"questions\": []}"));
        for (at, way) in [Way::Several, Way::Number, Way::Say, Way::One]
            .into_iter()
            .enumerate()
        {
            let options = vec!["a".into(), "b".into()];
            let text = "Which?".into();
            let other = card(&format!("1. Draw {at}"));
            c.set(&other, Some(Choice::Changed { text, way, options }));
        }
    })
    .expect("save");
    two.set_answer(&sheet.cards[1], Answer::Chosen(vec!["Yes".into()]))
        .expect("save");
    let again = ChildWork::open(layout).expect("open");
    assert_eq!(again.checked(), two.checked());
    assert_eq!(again.checked().cards.len(), 6);
    assert!(again.checked().help.is_some());
    // A file with a decision nobody knows is left alone.
    let raw = fs::read_to_string(again.path()).expect("file");
    fs::write(again.path(), raw.replace("\"mine\"", "\"maybe\"")).expect("write");
    let next = ChildWork::open(layout).expect("open");
    assert_ne!(next.path(), again.path());
    assert_eq!(next.checked(), &Checked::default());
}

#[test]
fn a_question_written_by_hand_is_checked_for_size_and_choices() {
    let from = &read_worksheet("1. Draw a cat.").cards[0];
    let make = |text: &str, way, options: &[&str]| {
        let options: Vec<String> = options.iter().map(|&s| s.to_owned()).collect();
        by_hand(from, text, way, &options)
    };
    for (text, way, options) in [
        ("", Way::Say, &[][..]),
        ("\u{2605}", Way::Say, &[]),
        ("What?", Way::One, &["cat"]),
        ("What?", Way::One, &["cat", "Cat"]),
        ("What?", Way::One, &["cat", "\u{2605}"]),
        (
            "What?",
            Way::Several,
            &["1", "2", "3", "4", "5", "6", "7", "8", "9"],
        ),
        (
            "What?",
            Way::One,
            &["cat", "a word that is much too long for any button here"],
        ),
    ] {
        assert!(make(text, way, options).is_err(), "{text} {options:?}");
    }
    assert!(make(&"long ".repeat(200), Way::Say, &[]).is_err());
    let sum = make("4 + 5 = ", Way::Number, &[]).expect("sum");
    assert_eq!((sum.answer, sum.picture.is_some()), (Some(9), true));
    let other = make("How old is Max?", Way::Number, &[]).expect("number");
    assert_eq!(
        (other.answer, other.task),
        (None, Task::Number { highest: 99 })
    );
    assert_eq!(make("Why?", Way::Say, &[]).expect("say").task, Task::Say);
}

#[test]
fn the_printed_page_has_directions_stories_and_open_lines() {
    let text = "Read the story.\n\nPam has a pet hen. The hen is brown.\n\n1. What color is the hen?\n2. Draw the hen.\n\nCircle the correct answer.\n3. Which one is a pet?\n   A. cat\n   B. rock\n\nUse the chart.\n4. Draw a star.\n";
    let job = Job::new(EducationLevel::Grade(1), text);
    let sheet = read_worksheet(text);
    assert_eq!(sheet.cards[1].above, "Read the story.");
    assert!(
        sheet.cards[1]
            .story
            .as_deref()
            .is_some_and(|s| s.contains("pet hen"))
    );
    let work = ChildWork::open(&job.intake.layout).expect("open");
    let page = work.write_page(&sheet, "Sam").expect("page");
    let html = fs::read_to_string(page).expect("html");
    let at = |part: &str| html.find(part).unwrap_or_else(|| panic!("{part}: {html}"));
    assert!(at("Read the story.") < at("Pam has a pet hen"));
    assert!(at("Pam has a pet hen") < at("1. What color"));
    assert!(at("2. Draw the hen.") < at("Circle the correct answer."));
    assert!(at("Circle the correct answer.") < at("3. Which one is a pet?"));
    assert!(at("Use the chart.") < at("4. Draw a star."));
    assert_eq!(html.matches("Pam has a pet hen").count(), 1);
}
