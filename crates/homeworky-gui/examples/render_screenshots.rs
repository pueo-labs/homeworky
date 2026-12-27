//! Renders the documentation gallery into a target directory (default: `docs/screenshots`)
//! using a clean synthetic workspace and Slint's software renderer.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use homeworky::deliver::{VoiceOptions, run_voice_and_deliver};
use homeworky::fun::FunTone;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::{DataDir, JobLayout};
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::qa::{QaReport, RubricAssessment, RubricRating};
use homeworky::sources::{SourceKind, SourceRecord, append_source_record};
use homeworky_gui::render_scaled_gallery;

fn main() -> ExitCode {
    let out_dir = env::args()
        .nth(1)
        .map_or_else(|| PathBuf::from("docs/screenshots"), PathBuf::from);
    let root = env::temp_dir().join(format!("homeworky-demo-shots-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data = DataDir::new(&root);

    let result = seed_and_render(&data, &out_dir);
    let _ = fs::remove_dir_all(&root);
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn seed_and_render(data: &DataDir, out_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let profile = Profile {
        id: "alex".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(10),
        language: "en".into(),
        location: Some("Houston, TX, USA".into()),
        locale: "en-US".into(),
        culture: "US".into(),
        course: Some("Environmental Science 201".into()),
        about_me: Some(
            "Interested in urban ecology, civic engineering, and clear everyday examples.".into(),
        ),
        personal_notes: vec![
            "I think best with concrete local engineering analogies and direct counterarguments."
                .into(),
        ],
        learning_patterns: vec![
            "2025-2026 Biology 101: Cell Respiration Lab".into(),
            "Preference from retune: keep topic sentences crisp and direct".into(),
        ],
        style_guide: Some("APA".into()),
        writing_preferences: Some(
            "Active voice, concise paragraphs, clear topic sentences, concrete evidence.".into(),
        ),
    };
    ProfileStore::new(data).save(&profile)?;
    let mut env_course =
        homeworky::courses::CourseContext::new("env-201", "Environmental Science 201");
    env_course.academic_year = Some("2026-2027".into());
    env_course.term = Some("Fall 2026".into());
    env_course.instructor = Some("Dr. Patel".into());
    env_course.default_style_guide = Some("APA".into());
    homeworky::courses::CourseStore::new(data).save(&env_course)?;

    let intake = run_intake(
        data,
        &profile,
        &IntakeRequest {
            job_id: "green-roofs".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: concat!(
                    "Title: Urban Green Roofs Essay\n",
                    "Name: _______________\n",
                    "Course: Environmental Science 201\n",
                    "Date: _______________\n",
                    "Write a 400 word APA essay analyzing urban green roofs.\n",
                    "1. Analyze stormwater runoff impacts.\n",
                    "2. Address retrofit cost counterarguments.\n",
                    "Rubric:\n",
                    "| Criterion | Weight |\n",
                    "| --- | --- |\n",
                    "| Evidence and Citations | 50% |\n",
                    "| Counterargument and Balance | 50% |\n",
                )
                .into(),
            }],
            explicit_date: Some("December 14, 2026".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 14,
            },
        },
    )?;

    seed_sources_and_draft(&intake.layout)?;
    let qa = build_demo_qa();
    fs::write(
        intake.layout.qa_report_path(),
        qa.to_json().to_pretty_string(),
    )?;

    let bind = ProfileBind::read_from_job(&intake.layout)?;
    run_voice_and_deliver(
        &intake.layout,
        &intake.requirements,
        &bind,
        Some(&qa),
        1,
        &VoiceOptions {
            retonr_binary: None,
            export_docx: false,
            fun_tone: FunTone::Chill,
        },
    )?;

    let percent = env::args()
        .nth(2)
        .map_or(Ok(100), |arg| arg.parse::<u16>())?;
    for path in render_scaled_gallery(data, out_dir, percent)? {
        println!("Rendered {}", path.display());
    }
    Ok(())
}

fn seed_sources_and_draft(layout: &JobLayout) -> Result<(), Box<dyn std::error::Error>> {
    append_source_record(
        &layout.sources_path(),
        &SourceRecord {
            id: "S1".into(),
            kind: SourceKind::ProvidedReading,
            title: "Municipal Green Roof Stormwater Monitoring Report".into(),
            url_or_citation: "course-pack/ch04-stormwater.pdf".into(),
            retrieved_at_epoch_secs: 1_797_206_400,
            route: "user".into(),
            excerpt: "Extensive sedum roofs retained 45% to 65% of summer peak rainfall across 14 monitored municipal rooftops.".into(),
            stored_path: "sources/s1.txt".into(),
        },
    )?;
    append_source_record(
        &layout.sources_path(),
        &SourceRecord {
            id: "S2".into(),
            kind: SourceKind::ProvidedReading,
            title: "Urban Building Envelope Lifecycle Cost Study".into(),
            url_or_citation: "course-pack/ch05-retrofits.pdf".into(),
            retrieved_at_epoch_secs: 1_797_206_400,
            route: "user".into(),
            excerpt: "Older commercial roofs require structural assessment, yet membrane longevity and cooling savings recover capital costs over 18 to 25 years.".into(),
            stored_path: "sources/s2.txt".into(),
        },
    )?;
    fs::write(
        layout.draft_dir().join("full-draft.md"),
        concat!(
            "## Stormwater Runoff Reduction\n\n",
            "Urban green roofs lower summer stormwater peak runoff by **45 to 65 percent** across monitored municipal districts [S1]. ",
            "By capturing early rainfall inside lightweight engineered soil and hardy sedum layers, vegetated rooftops delay runoff peaks before street drains saturate.\n\n",
            "- Absorbs intense summer cloudbursts at the roofline instead of overloading storm sewers [S1]\n",
            "- Lowers afternoon roof membrane temperatures, trimming seasonal cooling demand [S2]\n\n",
            "## Weighing Retrofit Cost Counterarguments\n\n",
            "Critics reasonably point out that older brick and steel buildings often need structural reinforcement before adding wet soil loads [S2]. ",
            "Even with higher upfront installation budgets, however, extended roof membrane life and lower stormwater fees typically recover capital expenses across an **18-to-25-year** horizon [S2].\n\n",
            "> Cities get the strongest return when they target flat-roofed schools, libraries, and transit depots scheduled for routine reroofing [S2].\n",
        ),
    )?;
    Ok(())
}

fn build_demo_qa() -> QaReport {
    QaReport {
        schema_version: 1,
        job_id: "green-roofs".into(),
        word_count: 142,
        estimated_pages: 1,
        length_ok: true,
        unresolved_citations: Vec::new(),
        unused_sources: Vec::new(),
        missing_headings: Vec::new(),
        header_fields_ok: true,
        stock_phrasing_hits: Vec::new(),
        rubric_assessments: vec![
            RubricAssessment {
                criterion_id: "R1".into(),
                criterion_name: "Evidence and Citations".into(),
                rating: RubricRating::Met,
                evidence: "Cites [S1] and [S2] on runoff retention and lifecycle payback.".into(),
                critique: None,
            },
            RubricAssessment {
                criterion_id: "R2".into(),
                criterion_name: "Counterargument and Balance".into(),
                rating: RubricRating::Met,
                evidence:
                    "Addresses structural load and upfront cost limits before weighing payback."
                        .into(),
                critique: None,
            },
        ],
        claims_to_verify: Vec::new(),
        level_plausibility_note: "Pitched cleanly to grade-10 clarity and vocabulary.".into(),
        deterministic_ok: true,
    }
}
