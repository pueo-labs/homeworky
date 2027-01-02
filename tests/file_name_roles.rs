//! The role a file gets from its name alone.

use homeworky::intake::{NameHint, hint_from_name};

#[test]
fn homework_about_reading_or_examples_is_still_homework() {
    for name in [
        "Reading Comprehension Worksheet.docx",
        "reading-comprehension-week-4.pdf",
        "ReadingQuestions.pdf",
        "Chapter 5 Questions.pdf",
        "chapter_3_quiz.txt",
        "Article homework.odt",
        "Examples and exercises.pdf",
        "Sample mean practice.pdf",
        "prior-knowledge-worksheet.md",
        "rubric-scan.pdf",
    ] {
        assert_eq!(hint_from_name(name), NameHint::Assignment, "{name}");
    }
}

#[test]
fn earlier_work_samples_and_readings_keep_their_role() {
    for name in [
        "prior-sample.txt",
        "previous-homework.docx",
        "Previous quiz.pdf",
        "Example essay.md",
        "old_draft_2.txt",
        "model-essay.txt",
        "PriorEssay.docx",
    ] {
        assert_eq!(hint_from_name(name), NameHint::Example, "{name}");
    }
    for name in [
        "Chapter 5.pdf",
        "chapter12.txt",
        "textbook.pdf",
        "Assigned reading.pdf",
        "article.txt",
    ] {
        assert_eq!(hint_from_name(name), NameHint::Reading, "{name}");
    }
}

#[test]
fn a_word_inside_another_word_says_nothing() {
    for name in [
        "Spreading seeds.docx",
        "Priority list.txt",
        "Sampler quilt.pdf",
        "green-roofs.md",
        "5.a.pdf",
    ] {
        assert_eq!(hint_from_name(name), NameHint::None, "{name}");
    }
}
