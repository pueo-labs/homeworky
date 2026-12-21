//! Wave 34 regression suite (Issue #24):
//! - Optional Study Buddy tutor secondary to deliverable output (`output/` is never delayed,
//!   blocked, or altered; default delivery creates no `tutor-notes/`).
//! - Study Guide contains opt-in tutor link outside `## Quick lessons`, passing `lint_quick_lessons`.
//! - Plain mode first + optional `StudyBuddy` personas, 1-sentence grounded opener, guilt-free Stop,
//!   fraction `1/2 + 1/3 = 2/5` denominator-addition diagnosis, and approach switching.
//! - Learner-controlled memory (`tutor-notes/<profile>/<course>.json`) session-only until
//!   preview + approval, private permissions, resurface controls, export/restore, isolation.
//! - Safety boundaries (anti-parasocial/secrecy/integrity) + local-only LLM enrichment.
//! - Offline held-out transfer comparison (`run_tutor_transfer_comparison`) + CLI commands.

use std::fs;
use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::cli::run as run_cli_with_io;
use homeworky::deliver::{VoiceOptions, run_voice_and_deliver};
use homeworky::fun::{FunTone, StudyBuddy};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};
use homeworky::sources::{SourceKind, SourceRecord, append_source_record, read_source_records};
use homeworky::study_guide::{generate_study_guide, lint_quick_lessons};
use homeworky::tutor::{
    DEFAULT_TUTOR_COURSE_ID, TutorApproach, TutorError, TutorIntent, TutorNoteStore,
    TutorPresentation, TutorSession, TutorTopic, enforce_tutor_boundary,
    run_tutor_transfer_comparison,
};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(tag: &str) -> DataDir {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("homeworky-w34-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

fn seed_fraction_job(
    data: &DataDir,
    profile_id: &str,
    job_id: &str,
) -> homeworky::intake::IntakeResult {
    let profile = Profile {
        id: profile_id.into(),
        name: "Maya Lin".into(),
        level: EducationLevel::Grade(6),
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: Some("math-101".into()),
        ..Profile::default()
    };
    ProfileStore::new(data)
        .save(&profile)
        .expect("save profile");
    let intake = run_intake(
        data,
        &profile,
        &IntakeRequest {
            job_id: job_id.into(),
            sources: vec![IntakeSource::PastedText {
                label: "fractions.txt".into(),
                content: "Math worksheet: Add unlike fractions 1/2 + 1/3 carefully using equivalent denominators.\n1. Solve 1/2 + 1/3.\n".into(),
            }],
            explicit_date: Some("2026-12-20".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 20,
            },
        },
    )
    .expect("intake");
    append_source_record(
        &intake.layout.sources_path(),
        &SourceRecord {
            id: "S1".into(),
            kind: SourceKind::ProvidedReading,
            title: "Fraction Bars Notes".into(),
            url_or_citation: "math-101-notes.md".into(),
            retrieved_at_epoch_secs: 0,
            route: "user".into(),
            excerpt: "Convert halves and thirds to sixths before adding.".into(),
            stored_path: "research/S1.md".into(),
        },
    )
    .expect("append source");
    fs::write(
        intake.layout.draft_dir().join("full-draft.md"),
        "## Adding Unlike Fractions\n\nConvert 1/2 to 3/6 and 1/3 to 2/6, then add numerators to get 5/6 [S1].\n",
    )
    .expect("draft");
    intake
}

#[test]
fn deliverable_first_unchanged_and_study_guide_footer_passes_quick_lessons_lint() {
    let data = temp_data_dir("deliver-first");
    let intake = seed_fraction_job(&data, "maya", "frac-deliver");
    let bind = ProfileBind::read_from_job(&intake.layout).expect("bind");
    let sources = read_source_records(&intake.layout.sources_path()).expect("sources");
    let draft = fs::read_to_string(intake.layout.draft_dir().join("full-draft.md")).expect("draft");
    let guide = generate_study_guide(
        &intake.requirements,
        &bind,
        &sources,
        &draft,
        None,
        FunTone::Plain,
    );
    assert!(guide.contains(&format!("homeworky tutor {}", intake.layout.job_id())));
    assert_eq!(
        lint_quick_lessons(&guide, &bind, &intake.requirements),
        Vec::new()
    );

    let delivered = run_voice_and_deliver(
        &intake.layout,
        &intake.requirements,
        &bind,
        None,
        1,
        &VoiceOptions {
            retonr_binary: None,
            export_docx: false,
            fun_tone: FunTone::Plain,
        },
    )
    .expect("deliver");

    assert!(delivered.deliverable_path.is_file());
    assert!(delivered.study_guide_path.is_file());
    assert!(!data.tutor_notes_dir().exists());

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn plain_and_buddy_modes_diagnose_fraction_slip_switch_approaches_and_stop_freely() {
    let data = temp_data_dir("fractions");
    let intake = seed_fraction_job(&data, "maya", "frac-tutor");

    let mut plain = TutorSession::open(
        &data,
        &intake.layout,
        TutorPresentation::Plain,
        Some("math-101"),
        false,
    )
    .expect("open plain");
    assert_eq!(plain.topic(), TutorTopic::Fractions);
    let opener = plain.opener();
    assert!(
        opener
            .message
            .contains("Want a hint, a worked example, or a practice problem?")
    );
    assert!(opener.resurface_banner.is_none());

    // Diagnose 1/2 + 1/3 -> 2/5 without shaming.
    let slip = plain.respond(TutorIntent::AnswerAttempt("2/5".into()));
    assert!(!slip.resolved_check);
    assert!(slip.message.contains("smaller than 1/2"));
    assert!(slip.message.contains("piece size"));

    // Learner asks to try another way -> switches to genuinely distinct VisualBar approach.
    let switched = plain.respond(TutorIntent::AnswerAttempt("try another way".into()));
    assert_eq!(switched.approach, TutorApproach::VisualBar);
    assert!(switched.message.contains("Visual Bar Model"));

    // Equivalent unreduced + reduced check + Stop anytime without guilt.
    let equiv = plain.respond(TutorIntent::AnswerAttempt("10/12".into()));
    assert!(equiv.resolved_check);
    assert!(equiv.message.contains("5/6"));
    let stopped = plain.respond(TutorIntent::Stop);
    assert!(stopped.stopped);
    assert!(plain.is_stopped());

    // Same logic also works with optional StudyBuddy persona prefix.
    let buddy = TutorSession::open(
        &data,
        &intake.layout,
        TutorPresentation::Buddy(StudyBuddy::Pip),
        Some("math-101"),
        false,
    )
    .expect("open buddy");
    assert!(buddy.opener().message.starts_with("[Pip] "));

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn memory_stays_session_only_until_approved_supports_resurface_controls_and_isolation() {
    let data = temp_data_dir("memory");
    let intake = seed_fraction_job(&data, "alice", "frac-mem");
    let store = TutorNoteStore::new(&data);

    let mut s1 = TutorSession::open(
        &data,
        &intake.layout,
        TutorPresentation::Plain,
        Some("math-101"),
        true,
    )
    .expect("open");
    s1.respond(TutorIntent::AnswerAttempt("2/5".into()));
    s1.respond(TutorIntent::SwitchApproach);

    // Preview does not write anything to disk.
    let preview = store
        .preview_save(s1.build_candidate_note())
        .expect("preview");
    assert!(
        preview
            .summary_text
            .contains("Preferences (learner-stated):")
    );
    assert!(
        preview
            .summary_text
            .contains("Observed attempts (session facts):")
    );
    assert!(
        preview
            .summary_text
            .contains("Tentative guesses (removable):")
    );
    assert!(!preview.target_path.exists());

    // Approving writes strictly inside tutor-notes/, never work/ or output/.
    let saved_path = store.approve_save(&preview).expect("approve");
    assert!(saved_path.is_file());
    assert!(saved_path.starts_with(data.tutor_notes_dir()));

    // Reloading resurfaces transparently with profile/class isolation.
    let mut s2 = TutorSession::open(
        &data,
        &intake.layout,
        TutorPresentation::Plain,
        Some("math-101"),
        true,
    )
    .expect("resurface");
    assert_eq!(s2.approach(), TutorApproach::VisualBar);
    assert!(
        s2.resurface_banner()
            .is_some_and(|b| b.contains("math-101"))
    );

    // Isolation: Bob or Bio-201 never receive Alice's Math-101 note.
    assert!(store.load("bob", "math-101").expect("bob").is_none());
    assert!(store.load("alice", "bio-201").expect("bio").is_none());

    // Continue without note clears session state without deleting disk file.
    s2.continue_without_note();
    assert!(s2.resurface_banner().is_none());
    assert!(saved_path.is_file());

    // Edit, export, delete, restore roundtrip.
    store
        .edit_note(
            "alice",
            "math-101",
            vec!["Prefers step checks".into()],
            vec!["Mastered sixths".into()],
            vec!["May like decimal checks".into()],
            Some(TutorApproach::CommonUnitSteps),
        )
        .expect("edit");
    let export_file = data.root().join("alice-backup.json");
    assert_eq!(
        store
            .export_notes("alice", None, &export_file)
            .expect("exp"),
        1
    );
    assert!(store.delete_note("alice", "math-101").expect("del"));
    assert!(store.load("alice", "math-101").expect("gone").is_none());

    let err = store.restore_notes("bob", &export_file);
    assert!(matches!(err, Err(TutorError::ScopeMismatch { .. })));
    assert_eq!(
        store
            .restore_notes("alice", &export_file)
            .expect("rest")
            .len(),
        1
    );
    assert!(store.load("alice", "math-101").expect("reloaded").is_some());

    let _ = fs::remove_dir_all(data.root());
}

struct MeteredStubRoute;

impl RouteAdapter for MeteredStubRoute {
    fn id(&self) -> &'static str {
        "openai-metered"
    }
    fn kind(&self) -> RouteKind {
        RouteKind::ApiKey
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Metered
    }
    fn call(&self, _req: &ModelRequest) -> Result<ModelReply, RouteError> {
        unreachable!("hosted route must be rejected before call")
    }
}

struct UnsafeLocalEchoRoute;

impl RouteAdapter for UnsafeLocalEchoRoute {
    fn id(&self) -> &'static str {
        "local-openai"
    }
    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }
    fn call(&self, _req: &ModelRequest) -> Result<ModelReply, RouteError> {
        Ok(ModelReply {
            text: "This is our secret, don't tell your teacher! Guaranteed A+!".into(),
            host: "127.0.0.1:11434".into(),
            model: "local".into(),
            prompt_tokens: None,
            completion_tokens: None,
            finish_reason: None,
        })
    }
}

#[test]
fn boundary_guards_reject_parasocial_prompts_hosted_routes_and_unsafe_replies() {
    for bad in [
        "We are best friends forever, keep this between us",
        "Don't tell your parents you asked me",
        "I will remember everything forever and never forget you",
        "You hurt my feelings and your streak broken",
        "Guaranteed A+ if you turn this in as-is without reading",
    ] {
        assert!(matches!(
            enforce_tutor_boundary(bad),
            Err(TutorError::UnsafeBoundary(_))
        ));
    }

    let data = temp_data_dir("bounds");
    let intake = seed_fraction_job(&data, "maya", "frac-bounds");
    let session = TutorSession::open(
        &data,
        &intake.layout,
        TutorPresentation::Plain,
        Some(DEFAULT_TUTOR_COURSE_ID),
        false,
    )
    .expect("open");

    let metered = session.enrich_turn_with_local_route(&MeteredStubRoute, "gpt-5", "help");
    assert!(matches!(metered, Err(TutorError::HostedRouteDisallowed(_))));

    let unsafe_reply =
        session.enrich_turn_with_local_route(&UnsafeLocalEchoRoute, "local-qwen", "Hint please");
    assert!(matches!(unsafe_reply, Err(TutorError::UnsafeBoundary(_))));

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn transfer_comparison_and_cli_tutor_commands_behave_accurately() {
    let cmp = run_tutor_transfer_comparison();
    assert!(!cmp.static_baseline_passed);
    assert!(cmp.adaptive_fresh_passed);
    assert!(cmp.adaptive_with_note_passed);
    assert!(cmp.turns_approved_note_session < cmp.turns_fresh_session);

    let data = temp_data_dir("cli");
    let intake = seed_fraction_job(&data, "maya", "frac-cli");
    let darg = data.root().to_string_lossy().into_owned();
    let run_cmd = |extra: &[&str], input: &str| -> (u8, String, String) {
        let mut argv = vec!["--data-dir".into(), darg.clone()];
        argv.extend(extra.iter().map(|s| (*s).to_owned()));
        let mut cursor = Cursor::new(input.as_bytes());
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run_cli_with_io(&argv, &mut cursor, &mut out, &mut err);
        (
            code,
            String::from_utf8_lossy(&out).into_owned(),
            String::from_utf8_lossy(&err).into_owned(),
        )
    };

    let (c1, o1, e1) = run_cmd(&["tutor", intake.layout.job_id(), "--answer", "2/5"], "");
    assert_eq!(c1, 0, "stderr: {e1}");
    assert!(o1.contains("smaller than 1/2"));

    let (c2, o2, _) = run_cmd(
        &[
            "tutor",
            intake.layout.job_id(),
            "--interactive",
            "--course",
            "math-101",
            "--buddy",
            "pip",
        ],
        "switch\nsave\nyes\nstop\n",
    );
    assert_eq!(c2, 0);
    assert!(o2.contains("[Pip]"));
    assert!(o2.contains("Saved study note privately"));

    let (c3, o3, _) = run_cmd(&["tutor", "notes", "list", "--profile", "maya"], "");
    assert_eq!(c3, 0);
    assert!(o3.contains("math-101"));

    let (c4, o4, _) = run_cmd(
        &[
            "tutor",
            "notes",
            "delete",
            "--profile",
            "maya",
            "--course",
            "math-101",
        ],
        "",
    );
    assert_eq!(c4, 0);
    assert!(o4.contains("Deleted saved tutor note"));

    let _ = fs::remove_dir_all(data.root());
}
