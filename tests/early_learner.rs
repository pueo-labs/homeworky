//! Worksheets for children who cannot read yet: questions, spoken answers and saved work.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use homeworky::early::{
    Answer, Card, ChildWork, Task, Worksheet, assignment_text, is_early, read_worksheet,
    school_grade, understand,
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

/// One line per question: name, kind, known number, choices or text.
fn outline(sheet: &Worksheet) -> Vec<String> {
    sheet
        .cards
        .iter()
        .map(|c| {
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
                Task::GrownUp { why } => format!("grown-up {why}"),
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
        })
        .collect()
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

const UNKNOWN: &str =
    "grown-up I could not turn this into a question to tap. Please ask it yourself.";
const PAPER: &str = "grown-up This one needs a pencil, crayons or scissors. Please do it on paper.";
const PICTURE: &str =
    "grown-up This one needs the picture on the paper, and I cannot see it. Please do it together.";

/// Compares a worksheet with one expected line per question.
fn reads_as(text: &str, expected: &[String]) {
    let got = outline(&read_worksheet(text));
    for (got, expected) in got.iter().zip(expected) {
        assert_eq!(got, expected);
    }
    assert_eq!(got.len(), expected.len(), "{got:#?}");
}

fn card(text: &str) -> Card {
    let sheet = read_worksheet(text);
    sheet.for_child().next().expect("a question").clone()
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
            "8 number 20 = - :: Look at your paper. Count the ducks in the picture.".into(),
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
            format!("5 {PAPER} :: Write your name. ___"),
            format!("6a {PAPER} :: Trace the letter B."),
            "6b one [c|d|e] :: Tap the letter that comes next.".into(),
            format!("7 {UNKNOWN} :: Spell the name of your pet."),
        ],
    );
    let sheet = read_worksheet(WORDS);
    assert!(sheet.notes[0].contains("answer key"), "{:?}", sheet.notes);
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
            format!("7 {PICTURE} :: Look at the picture. What is the bird doing?"),
            "8 grown-up This one has a table, and I cannot ask about tables. Please do it together. :: | day | sun |\n| Mon | yes |".into(),
        ],
    );
}

#[test]
fn only_plain_number_stories_are_worked_out() {
    let asks = |id: &str, rest: &str| format!("{id} number 20 = - :: {rest}");
    reads_as(
        STORIES,
        &[
            "1 say :: What is the name of the dog?".into(),
            "2 one [brown|white|black] :: What color is Bo?".into(),
            "3 number 10 = 5 :: Mia has 3 red balls and 2 blue balls. How many balls does she have in all? circle[3, 2]-0".into(),
            "4 number 10 = 5 :: There are 8 birds. 3 birds fly away. How many birds are left? circle[8]-3".into(),
            // An age, a comparison and a multiplication: no answer is claimed.
            asks("5", "Tom is 6 years old. He has 2 cats. How many pets does he have in all?"),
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
    reads_as(
        UNNUMBERED,
        &[
            "1 some [apple|chair|pear] :: Tap the fruits.".into(),
            "2 number 20 = - :: How many legs does a dog have?".into(),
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
            "1b number 10 = 2 :: 2 frogs hop away. How many frogs are left? circle[4]-2".into(),
            "2 number 99 = 37 :: 23 + 14 = ?".into(),
            "3 grown-up The numbers here are too big to tap. Please do it on paper. :: 60 + 70 = ___"
                .into(),
            "1 say :: What color is grass?".into(),
            "2-2 one [4|9|7] :: Tap the biggest number.".into(),
            format!("3-2 {UNKNOWN} :: How many apples are there? (apple, pear, apple)"),
            format!("4 {PICTURE} :: Question 4"),
        ],
    );
    let mut ids: Vec<&str> = sheet.cards.iter().map(|c| c.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), sheet.cards.len());
}

#[test]
fn a_sheet_in_another_language_goes_to_the_grown_up() {
    let sheet = read_worksheet(
        "1. Cuenta las manzanas y escribe el n\u{fa}mero: ___\n2. \u{bf}De qu\u{e9} color es el sol?\n",
    );
    assert_eq!(sheet.cards.len(), 2);
    assert_eq!(sheet.for_child().count(), 0);
}

#[test]
fn strange_and_huge_input_is_bounded() {
    let long = "1. Count (".to_owned() + &"apple, ".repeat(50_000) + ") ___";
    let many: Vec<String> = (0..5_000).map(|n| format!("{n}. Is it red? ___")).collect();
    let many = many.join("\n");
    let nested = "(".repeat(20_000);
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
    ] {
        let sheet = read_worksheet(text);
        assert!(sheet.cards.len() <= 400, "{}", sheet.cards.len());
        for card in &sheet.cards {
            assert!(card.show.chars().count() < 2_000);
            if let Some(picture) = &card.picture {
                assert!(homeworky::figures::render(&picture.spec()).is_ok());
            }
        }
    }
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
    ] {
        assert_eq!(understand(&count, said), None, "{said}");
    }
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
    assert_eq!(understand(&words, "the spoon"), None);
    let sort = card("1. Sort each item into `Living` or `Non-Living`:\n - Dog: ___\n - Rock: ___");
    assert_eq!(understand(&sort, "living"), chosen(&["Living"]));
    for said in ["non living", "nonliving", "not living"] {
        assert_eq!(understand(&sort, said), chosen(&["Non-Living"]), "{said}");
    }
    let ask = card("1. Is a fish an animal? (yes/no)");
    assert_eq!(understand(&ask, "yeah"), chosen(&["Yes"]));
    assert_eq!(understand(&ask, "yes no"), None);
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
    assert_eq!(read_worksheet(essay).for_child().count(), 0);
}
