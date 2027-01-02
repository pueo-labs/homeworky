//! The original file of a readable assignment stays in `brief/` without being called unread.

use std::fs;

use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};

#[test]
fn original_document_is_kept_unchanged_and_is_not_a_gap() {
    let root = std::env::temp_dir().join(format!("homeworky-original-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data = DataDir::new(root.join("data"));
    let profile = Profile {
        id: "alex".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(8),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let original = root.join("quiz.pdf");
    let bytes = b"%PDF-1.7 \xff\x00 worksheet";
    fs::write(&original, bytes).expect("write");
    let request = |job_id: &str, original| IntakeRequest {
        job_id: job_id.into(),
        sources: vec![
            IntakeSource::PastedText {
                label: "quiz.pdf".into(),
                content: "Math Worksheet\n1. Solve 2x = 8.\n".into(),
            },
            IntakeSource::OriginalDocument(original),
        ],
        explicit_date: Some("2027-01-05".into()),
        level_override: None,
        today: CivilDate {
            year: 2027,
            month: 1,
            day: 5,
        },
    };

    let intake = run_intake(&data, &profile, &request("kept", original.clone())).expect("intake");
    let mut text_only = request("text-only", original.clone());
    text_only.sources.truncate(1);
    let text_only = run_intake(&data, &profile, &text_only).expect("intake");
    assert_eq!(
        intake.requirements.open_gaps, text_only.requirements.open_gaps,
        "keeping the file must not add a question"
    );
    let kept: Vec<_> = fs::read_dir(intake.layout.brief_dir())
        .expect("brief")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "pdf"))
        .collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(fs::read(&kept[0]).expect("copy"), bytes);
    assert_eq!(fs::read(&original).expect("original"), bytes);

    let missing = request("missing", root.join("gone.pdf"));
    assert!(run_intake(&data, &profile, &missing).is_err());
    assert!(!data.job("missing").expect("layout").brief_dir().exists());
    let _ = fs::remove_dir_all(&root);
}
