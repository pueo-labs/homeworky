//! Wave 48 regression suite:
//! - 2PL Item Response Theory (`irt_2pl_prob`, `irt_2pl_fisher_info`, `estimate_irt_eap`) and
//!   Maximum Fisher Information CAT (`select_next_cat_item`, `quiz` adaptive selection).
//! - Psycholinguistic readability indices (`estimate_syllables_en`, `compute_readability_metrics`,
//!   length-invariant `MATTR-50`, and `assess_level_readability_calibration`).

use homeworky::fun::FunTone;
use homeworky::helpers::{
    assess_level_readability_calibration, compute_readability_metrics, estimate_syllables_en,
};
use homeworky::profile::EducationLevel;
use homeworky::quiz::{
    QuestionKind, QuizQuestion, estimate_quiz_readiness, select_next_adaptive_question_index,
};
use homeworky::stats::{
    IrtItem, estimate_irt_eap, irt_2pl_fisher_info, irt_2pl_prob, select_next_cat_item,
};

#[test]
fn irt_eap_is_monotonic_finite_and_selects_max_fisher_cat_item() {
    let easy = IrtItem {
        difficulty: -1.0,
        discrimination: 1.0,
    };
    let mid = IrtItem {
        difficulty: 0.0,
        discrimination: 1.5,
    };
    let hard = IrtItem {
        difficulty: 1.2,
        discrimination: 1.2,
    };

    assert!((irt_2pl_prob(0.0, mid) - 0.5).abs() < 1e-12);
    assert!(irt_2pl_fisher_info(0.0, mid) > irt_2pl_fisher_info(2.5, mid));

    let empty = estimate_irt_eap(&[]);
    assert_eq!(empty.items_answered, 0);
    assert!((empty.standard_error - 1.0).abs() < 1e-12);

    let all_correct = estimate_irt_eap(&[(easy, true), (mid, true), (hard, true)]);
    let mixed = estimate_irt_eap(&[(easy, true), (mid, true), (hard, false)]);
    let all_wrong = estimate_irt_eap(&[(easy, false), (mid, false), (hard, false)]);

    assert!(all_correct.theta > mixed.theta && mixed.theta > all_wrong.theta);
    assert!(all_correct.theta.is_finite() && all_wrong.theta.is_finite());
    assert!(all_correct.theta < 4.0 && all_wrong.theta > -4.0);
    assert!(mixed.standard_error < empty.standard_error);
    assert_eq!(all_correct.readiness_band(), "advanced");
    assert_eq!(all_wrong.readiness_band(), "foundational");

    let chosen = select_next_cat_item(0.0, &[(0, easy), (1, mid), (2, hard)]);
    assert_eq!(chosen, Some(1));
}

#[test]
fn quiz_adaptive_cat_picks_informative_questions_across_readiness() {
    let mk = |num: usize, kind: QuestionKind| QuizQuestion {
        number: num,
        kind,
        prompt: format!("Question {num}"),
        expected_answer: "Answer".into(),
        key_terms: vec!["term".into()],
        numeric_contract: None,
        explanation: "Because [judgment].".into(),
        lesson_ref: "Lesson 1".into(),
        is_boss: false,
    };
    let bank = vec![
        mk(1, QuestionKind::Recall),
        mk(2, QuestionKind::Why),
        mk(3, QuestionKind::NearTransfer),
    ];
    let low_est = estimate_quiz_readiness(&bank, &[(1, false)]);
    assert!(low_est.theta < 0.0);

    let next_for_high = select_next_adaptive_question_index(&bank, &[(0, true)]);
    assert_eq!(next_for_high, Some(1));
    let _ = FunTone::Plain;
}

#[test]
fn readability_metrics_separate_grade_levels_and_mattr_stays_length_invariant() {
    assert_eq!(estimate_syllables_en("cat"), 1);
    assert_eq!(estimate_syllables_en("simple"), 2);
    assert_eq!(estimate_syllables_en("photosynthesis"), 5);

    let early = "Cats sleep in warm sunbeams on the soft green rug. Dogs run in the park with a red ball. Kids play tag and laugh all day. Birds sing up high in the tall green trees near the blue pond today. ".repeat(3);
    let graduate = "Psycholinguistic operationalizations of syntactic complexity differentiate developmental trajectories across longitudinal corpora by controlling extraneous morphological variability [S1]. Furthermore, epistemological calibration requires simultaneous triangulation of orthogonal computational instrumentation against Bayesian latent traits [S2]. ".repeat(3);

    let early_m = compute_readability_metrics(&early);
    let grad_m = compute_readability_metrics(&graduate);
    assert!(grad_m.flesch_kincaid_grade > early_m.flesch_kincaid_grade + 6.0);
    assert!(grad_m.automated_readability_index > early_m.automated_readability_index + 5.0);

    let base_60 = (0..60)
        .map(|i| format!("token{i}"))
        .collect::<Vec<_>>()
        .join(" ");
    let base_60_prose = format!("{base_60}.");
    let dup_240 = format!("{base_60}. ").repeat(4);
    let m1 = compute_readability_metrics(&base_60_prose);
    let m4 = compute_readability_metrics(&dup_240);
    assert!((m1.mattr_50 - m4.mattr_50).abs() < 0.05);

    let note_g2 = assess_level_readability_calibration(&early, &EducationLevel::Grade(2));
    assert!(note_g2.contains("within target readability range"));
    let note_phd = assess_level_readability_calibration(&early, &EducationLevel::Phd);
    assert!(note_phd.contains("below target readability range"));
}
