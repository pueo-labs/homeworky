//! Wave 44 regression suite:
//! - Exact Corbett and Anderson Bayesian Knowledge Tracing (`BktSkillState`) posterior updates,
//!   hint-attenuated transitions, `Novice`/`Developing`/`Mastered` bands, and exponential decay
//!   `retrievability_after_days` / `recommended_review_days`.
//! - Concept-anchored `TutorTopic::General` Socratic feedback + multilingual causal cues.
//! - `LearnLM` 5-principle `PedagogicalAudit` catching answer spoilers on hints and word overload.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, Profile, ProfileStore};
use homeworky::sources::{SourceKind, SourceRecord, append_source_record};
use homeworky::tutor::{
    BktSkillState, MasteryBand, PedagogicalAudit, TutorApproach, TutorIntent, TutorPresentation,
    TutorReply, TutorSession, TutorTopic, audit_tutor_pedagogy,
};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data(tag: &str) -> (PathBuf, DataDir) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w44-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    (root.clone(), DataDir::new(root))
}

#[test]
fn bkt_exact_posterior_hint_attenuation_and_forgetting_curve() {
    let mut unassisted = BktSkillState::default();
    assert_eq!(unassisted.mastery_band(), MasteryBand::Novice);
    assert_eq!(unassisted.mastery_band().as_str(), "novice");

    let mut hint_assisted = BktSkillState::default();
    unassisted.observe(true, false);
    hint_assisted.observe(true, true);
    assert!(unassisted.p_known > hint_assisted.p_known);
    assert!((hint_assisted.p_known - 0.325).abs() < 1e-6);
    assert!((unassisted.p_known - (2.0 / 3.0 + (1.0 / 3.0) * 0.20)).abs() < 1e-6);
    assert_eq!(unassisted.mastery_band(), MasteryBand::Developing);

    let before_err = unassisted.p_known;
    unassisted.observe(false, false);
    assert!(unassisted.p_known < before_err);

    for _ in 0..6 {
        unassisted.observe(true, false);
    }
    assert_eq!(unassisted.mastery_band(), MasteryBand::Mastered);
    assert!(unassisted.recommended_review_days() >= 2);

    let r0 = unassisted.retrievability_after_days(0.0);
    let r2 = unassisted.retrievability_after_days(2.0);
    let r10 = unassisted.retrievability_after_days(10.0);
    assert!((r0 - 1.0).abs() < 1e-12);
    assert!(r0 > r2 && r2 > r10 && r10 > 0.0);
}

#[test]
fn general_concept_tutor_gives_socratic_guidance_and_tracks_mastery() {
    let (root, data) = temp_data("general-bkt");
    let profile = Profile {
        id: "noah".into(),
        name: "Noah".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "w44-wetlands".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: "Title: Wetland Biofiltration Mechanism\nExplain how wetland reeds remove heavy metals from storm runoff.\n".into(),
            }],
            explicit_date: Some("2026-12-21".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 21,
            },
        },
    )
    .expect("intake");

    append_source_record(
        &intake.layout.sources_path(),
        &SourceRecord {
            id: "S1".into(),
            kind: SourceKind::ProvidedReading,
            title: "Biofiltration Handbook".into(),
            url_or_citation: "Biofiltration Handbook".into(),
            retrieved_at_epoch_secs: 1,
            route: "local".into(),
            excerpt: "Wetland reeds slow runoff and bind heavy metals in root biofilms.".into(),
            stored_path: "research/wetlands.md".into(),
        },
    )
    .expect("source");

    let mut session =
        TutorSession::open(&data, &intake.layout, TutorPresentation::Plain, None, false)
            .expect("open");
    assert_eq!(session.topic(), TutorTopic::General);
    assert_ne!(session.concept_keywords().len(), 0);

    let weak = session.respond(TutorIntent::AnswerAttempt(
        "plants clean dirt nicely today".into(),
    ));
    assert!(!weak.resolved_check);
    assert_eq!(session.mastery().observations, 1);
    let after_weak = session.mastery().p_known;
    assert!(after_weak < 0.25);
    assert_eq!(
        session
            .last_pedagogical_audit()
            .map(PedagogicalAudit::score_of_five),
        Some(5)
    );

    let strong = session.respond(TutorIntent::AnswerAttempt(
        "Wetland reeds slow storm runoff parce que root biofilms bind heavy metals effectively [S1]."
            .into(),
    ));
    assert!(strong.resolved_check);
    assert!(session.mastery().p_known > after_weak && session.mastery().p_known > 0.40);

    let second_strong = session.respond(TutorIntent::AnswerAttempt(
        "Slowing storm runoff gives wetland biofilms contact time because metals adsorb to roots [S1]."
            .into(),
    ));
    assert!(second_strong.resolved_check);
    assert_eq!(session.mastery().mastery_band(), MasteryBand::Developing);
    assert_eq!(
        session
            .last_pedagogical_audit()
            .map(PedagogicalAudit::score_of_five),
        Some(5)
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn pedagogical_audit_catches_hint_spoiler_and_excessive_cognitive_load() {
    let healthy_hint = TutorReply {
        message: "Hint 1: Find a shared denominator before adding numerators. What unit divides both 2 and 3?".into(),
        approach: TutorApproach::NumberLine,
        resurface_banner: None,
        stopped: false,
        resolved_check: false,
    };
    let ok = audit_tutor_pedagogy(&TutorIntent::Hint, &healthy_hint, Some("5/6"));
    assert_eq!(ok.score_of_five(), 5);

    let spoiled = TutorReply {
        message: "Try computing 5/6 as your final reduced fraction. Want another hint?".into(),
        approach: TutorApproach::NumberLine,
        resurface_banner: None,
        stopped: false,
        resolved_check: false,
    };
    let bad_spoiler = audit_tutor_pedagogy(&TutorIntent::Hint, &spoiled, Some("5/6"));
    assert!(!bad_spoiler.no_premature_spoiler);
    assert_eq!(bad_spoiler.score_of_five(), 4);

    let bloated = TutorReply {
        message: format!("{}?", "concept ".repeat(130)),
        approach: TutorApproach::NumberLine,
        resurface_banner: None,
        stopped: false,
        resolved_check: false,
    };
    let bad_load = audit_tutor_pedagogy(&TutorIntent::WorkedExample, &bloated, None);
    assert!(!bad_load.cognitive_load_ok);
    assert!(bad_load.summary().contains("load=false"));
}
