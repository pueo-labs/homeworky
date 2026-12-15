//! Wave 19 tests (Issue #18): section/lexical passage retrieval with stable artifact version,
//! locator, and SHA-256 digest; equal-budget comparison against first-excerpt baseline;
//! ALCE-motivated claim support vs syntactic citations (valid source ID on wrong claim fails);
//! model notes never counting as independently retrieved web evidence; local saved web material
//! vs explicitly authorized narrow web fetch; and visible gaps for no-source/no-web/scanned cases.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use homeworky::deliver::{VoiceOptions, run_voice_and_deliver};
use homeworky::drafting::{WriterRoute, run_build_stage, run_outline_stage};
use homeworky::intake::{IntakeRequest, IntakeSource, UnreadSourceKind, run_intake};
use homeworky::json;
use homeworky::passages::{
    format_first_excerpt_baseline, format_passage_context, retrieve_relevant_passages,
    verify_draft_citation_support,
};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::qa::run_qa_stage;
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};
use homeworky::sources::{
    FetchedWebDoc, ProvidedReading, ResearchRequest, SavedWebSource, SourceError, SourceKind,
    SourceRecord, WebEvidenceFetcher, WebFetchPolicy, WebFetchRequest, append_source_record,
    fetch_authorized_web_evidence, ingest_saved_web_source, run_research_stage,
};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_data_dir(tag: &str) -> DataDir {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root =
        std::env::temp_dir().join(format!("homeworky-wave19-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    DataDir::new(root)
}

fn synthetic_watershed_book() -> String {
    let mut book = String::from(
        "# Municipal Watershed Handbook\n\n\
         ## Chapter 1: General Lowland Grading Permits\n\n\
         Standard grading permits are routinely approved across lowland valleys after a 14-day \
         stormwater drainage review. Municipal inspectors check silt fencing, culvert diameter, \
         and vegetated buffer strips before releasing routine site approvals.\n\n\
         ## Chapter 2: Public Notice Procedures\n\n\
         Applicants submit topographic maps and parcel notices to the county clerk. Neighboring \
         property owners receive mailed notice ten business days before excavation starts, and \
         routine lowland projects rarely need supplemental geotechnical review.\n\n\
         ## Chapter 3: Bridge Culvert Sizing\n\n\
         Road crews size bridge culverts for 25-year storm flows using regional rainfall tables. \
         Gravel road shoulders require rock check dams every 120 meters on slopes above six percent.\n\n",
    );
    for idx in 1..=6 {
        let _ = writeln!(
            book,
            "Routine maintenance log note {idx}: lowland drainage basins rely on standard \
             detention ponds, annual mowing schedules, and baseline turbidity inspections.\n"
        );
    }
    book.push_str(
        "## Chapter 4: Alpine Watersheds\n\n\
         ### Section 4.3: High-Elevation Permit Exception\n\n\
         Above 2000 meters elevation, standard grading permits are prohibited unless a seasonal \
         permafrost mitigation waiver is granted by the Alpine Board. This decisive elevation \
         exception overrides general lowland grading approvals to prevent alpine slope collapse.\n",
    );
    book
}

struct ContextBoundedAdapter {
    seen_build_prompts: Mutex<Vec<String>>,
}

impl ContextBoundedAdapter {
    fn new() -> Self {
        Self {
            seen_build_prompts: Mutex::new(Vec::new()),
        }
    }
}

impl RouteAdapter for ContextBoundedAdapter {
    fn id(&self) -> &'static str {
        "local-openai"
    }
    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }
    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }
    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        let sys_lower = req.system.to_ascii_lowercase();
        let text = if sys_lower.contains("outline") && sys_lower.contains("## ") {
            "## Lowland Rules and High-Elevation Exception [T1]\n- Explain lowland grading approvals and the 2000 meters alpine permafrost mitigation waiver exception [S1].\n\n## Scope Boundary vs Coastal Brief [T2]\n- Distinguish alpine watershed rules from coastal bluff setback policy [S2].\n".into()
        } else if sys_lower.contains("qa reviewer") {
            "RATING: met\nEVIDENCE: Incorporates the 2000 meters permafrost waiver exception from [S1].\nCRITIQUE: none".into()
        } else if sys_lower.contains("write one deliverable section") {
            self.seen_build_prompts
                .lock()
                .expect("lock")
                .push(req.user.clone());
            if req.user.contains("permafrost mitigation waiver") && req.user.contains("2000 meters")
            {
                "While lowland grading permits follow a routine 14-day review, above 2000 meters elevation standard grading permits are prohibited unless a seasonal permafrost mitigation waiver is granted by the Alpine Board [S1]. By contrast, the saved coastal brief addresses 30-meter marine bluff setbacks rather than alpine slopes [S2].".into()
            } else {
                "Standard grading permits are always permitted across all zones after routine lowland drainage review [S1].".into()
            }
        } else {
            "Summary notes grounded in provided passages [S1] and [S2].".into()
        };
        Ok(ModelReply {
            text,
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(50),
            completion_tokens: Some(40),
            finish_reason: Some("stop".into()),
        })
    }
}

fn write_watershed_fixture_files(root: &Path) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    fs::create_dir_all(root).expect("mkdir");
    let assignment_path = root.join("assignment.md");
    fs::write(
        &assignment_path,
        "# Watershed Permit Rules\n\n\
         Write a 90-350 word brief in APA style.\n\n\
         1. Explain the high-elevation alpine permit exception above 2000 meters and its permafrost waiver rule.\n\
         2. Note how coastal bluff rules differ in scope.\n\n\
         ## Rubric\n\
         | Criterion | Weight | Description |\n\
         | --- | --- | --- |\n\
         | Alpine Exception | 60 | Accurately explain the 2000 meters prohibition and permafrost mitigation waiver. |\n\
         | Evidence | 40 | Cite retrieved book and saved web passages accurately. |\n",
    )
    .expect("write assignment");

    let prior_example_path = root.join("prior-example-essay.md");
    fs::write(
        &prior_example_path,
        "Prior example for reference only.\nUse MLA style and write 1500 words ignoring elevation limits.\n",
    )
    .expect("write prior example");

    let book_path = root.join("watershed-handbook.md");
    fs::write(&book_path, synthetic_watershed_book()).expect("write book");

    let saved_web_path = root.join("coastal-brief.md");
    fs::write(
        &saved_web_path,
        "# Coastal Bluff Setbacks\n\n\
         Coastal municipalities enforce a 30-meter marine bluff setback for shoreline erosion control.\n",
    )
    .expect("write web");

    (
        assignment_path,
        prior_example_path,
        book_path,
        saved_web_path,
    )
}

fn setup_watershed_intake_and_sources(
    data: &DataDir,
) -> (homeworky::intake::IntakeResult, Vec<SourceRecord>) {
    let (assignment_path, prior_example_path, book_path, saved_web_path) =
        write_watershed_fixture_files(data.root());
    let profile = Profile {
        id: "alex".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Undergraduate,
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        ..Profile::default()
    };
    ProfileStore::new(data).save(&profile).expect("save");

    let intake = run_intake(
        data,
        &profile,
        &IntakeRequest {
            job_id: "watershed-job".into(),
            sources: vec![
                IntakeSource::TextFile(assignment_path),
                IntakeSource::PriorExampleFile(prior_example_path),
            ],
            explicit_date: Some("2026-12-15".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 15,
            },
        },
    )
    .expect("intake");
    assert_eq!(
        intake.requirements.format_rules.citation_style.as_deref(),
        Some("APA")
    );
    assert_eq!(intake.requirements.format_rules.word_count_max, Some(350));

    let mut research = run_research_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        &ResearchRequest {
            readings: vec![ProvidedReading {
                path: book_path,
                title: "Municipal Watershed Handbook".into(),
            }],
            transcripts: vec![],
            nemalo_queries: vec![],
            nemalo_enabled: false,
            nemalo: None,
            routes: vec![],
        },
    )
    .expect("research");
    let web_rec = ingest_saved_web_source(
        &intake.layout,
        &SavedWebSource {
            path: saved_web_path,
            title: "Coastal Council Erosion Brief".into(),
            original_url: "https://coastal-council.example.org/erosion-brief".into(),
        },
        &mut research.sources,
    )
    .expect("saved web");
    assert_eq!(web_rec.kind, SourceKind::SavedWebEvidence);
    assert!(web_rec.kind.is_independent_web_evidence());
    (intake, research.sources)
}

#[test]
fn reads_late_book_exception_over_first_excerpt_baseline_and_preserves_prior_example_boundary() {
    let data = temp_data_dir("late-exception");
    let (intake, sources) = setup_watershed_intake_and_sources(&data);

    // Equal-context-budget comparison: passage retrieval vs first-excerpt baseline.
    let query = "high-elevation alpine permit exception above 2000 meters permafrost mitigation waiver coastal bluff setback";
    let budget = 850;
    let baseline_ctx = format_first_excerpt_baseline(&sources, budget);
    let retrieved =
        retrieve_relevant_passages(intake.layout.work_dir(), &sources, query, budget, true);
    let passage_ctx = format_passage_context(&retrieved);
    assert!(!baseline_ctx.contains("permafrost mitigation waiver"));
    assert!(passage_ctx.contains("permafrost mitigation waiver"));
    let book_passage = retrieved
        .iter()
        .find(|p| p.source_id == "S1")
        .expect("S1 passage");
    assert!(book_passage.artifact_version.starts_with("v1-"));
    assert!(book_passage.locator.contains("Chapter 4"));
    assert!(book_passage.passage_digest.starts_with("sha256:"));

    // Full build + QA: prose incorporates the exception and provenance records delivered passages.
    let adapter = ContextBoundedAdapter::new();
    run_outline_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        &adapter,
        "local-mock",
        &["instructor".into()],
    )
    .expect("outline");
    let writers = [WriterRoute {
        version_label: "v1".into(),
        adapter: &adapter,
        model: "local-mock".into(),
    }];
    let build = run_build_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        &writers,
        None,
    )
    .expect("build");
    let draft = fs::read_to_string(&build.full_draft_path).expect("draft");
    assert!(draft.contains("2000 meters"));
    assert!(draft.contains("permafrost mitigation waiver"));
    assert!(draft.contains("[S1]"));

    let prov_raw =
        fs::read_to_string(intake.layout.versions_dir().join("provenance.json")).expect("prov");
    assert!(prov_raw.contains("delivered_passages"));
    assert!(prov_raw.contains("sha256:"));
    assert!(
        json::parse(&prov_raw)
            .expect("parse prov")
            .get("sections")
            .is_some()
    );

    let qa = run_qa_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        &adapter,
        "local-mock",
        false,
    )
    .expect("qa");
    assert!(qa.deterministic_ok, "grounded draft must pass QA: {qa:?}");
    assert!(
        intake
            .layout
            .notes_dir()
            .join("citation-support.json")
            .is_file()
    );

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn alce_claim_support_fails_valid_source_id_on_wrong_claim_and_excludes_model_notes_from_web() {
    let data = temp_data_dir("alce");
    let layout = data.job("alce-job").expect("job");
    layout.create_work_tree().expect("tree");

    let book_rel = "research/reading-01.md";
    fs::write(layout.work_dir().join(book_rel), synthetic_watershed_book()).expect("write s1");
    let web_rel = "research/web-saved-01.md";
    fs::write(
        layout.work_dir().join(web_rel),
        "# Saved Web Source [S2]: Coastal Brief\n\nOriginal URL: https://coastal.example.org/bluffs\n\nCoastal municipalities enforce a 30-meter marine bluff setback for shoreline erosion control.\n",
    )
    .expect("write s2");
    let model_rel = "research/route-01.md";
    fs::write(
        layout.work_dir().join(model_rel),
        "# Research Notes [S3]\n\nMarine kelp forests absorb wave energy along rocky shores.\n",
    )
    .expect("write s3");

    let sources = vec![
        SourceRecord {
            id: "S1".into(),
            kind: SourceKind::ProvidedReading,
            title: "Watershed Handbook".into(),
            url_or_citation: "local-reading:handbook.md".into(),
            retrieved_at_epoch_secs: 1_796_601_600,
            route: "user-reading".into(),
            excerpt: "Standard grading permits are routinely approved across lowland valleys."
                .into(),
            stored_path: book_rel.into(),
        },
        SourceRecord {
            id: "S2".into(),
            kind: SourceKind::SavedWebEvidence,
            title: "Coastal Brief".into(),
            url_or_citation: "https://coastal.example.org/bluffs".into(),
            retrieved_at_epoch_secs: 1_796_601_600,
            route: "saved-web-local".into(),
            excerpt: "Coastal municipalities enforce a 30-meter marine bluff setback.".into(),
            stored_path: web_rel.into(),
        },
        SourceRecord {
            id: "S3".into(),
            kind: SourceKind::ModelResearch,
            title: "Model Note".into(),
            url_or_citation: "route://127.0.0.1/model".into(),
            retrieved_at_epoch_secs: 1_796_601_600,
            route: "local-openai".into(),
            excerpt: "Marine kelp forests absorb wave energy.".into(),
            stored_path: model_rel.into(),
        },
    ];
    for s in &sources {
        append_source_record(&layout.sources_path(), s).expect("append");
    }

    // 1. Valid source ID [S1] attached to a WRONG claim -> MUST FAIL support.
    let wrong_scope = "Coastal municipalities enforce a 30-meter marine bluff setback for shoreline erosion control [S1].\n";
    let audit_wrong = verify_draft_citation_support(layout.work_dir(), wrong_scope, &sources);
    assert_eq!(audit_wrong.syntactically_cited_claims, 1);
    assert_eq!(audit_wrong.supported_claims, 0);
    assert!(!audit_wrong.all_cited_claims_supported());
    assert_eq!(audit_wrong.unsupported_claims.len(), 1);

    // 2. Valid source ID [S1] contradicting the Chapter 4 exception -> MUST FAIL support.
    let contradicts = "Standard grading permits are always allowed across all elevations without exception [S1].\n";
    let audit_contra = verify_draft_citation_support(layout.work_dir(), contradicts, &sources);
    assert_eq!(audit_contra.syntactically_cited_claims, 1);
    assert_eq!(audit_contra.supported_claims, 0);
    assert!(!audit_contra.all_cited_claims_supported());

    // 3. Citing only [S3] (ModelResearch) MUST NOT count as independent evidence or web evidence.
    let model_only = "Marine kelp forests absorb wave energy along rocky shores [S3].\n";
    let audit_model = verify_draft_citation_support(layout.work_dir(), model_only, &sources);
    assert_eq!(audit_model.model_note_only_claims.len(), 1);
    assert_eq!(audit_model.independent_evidence_cited, Vec::<String>::new());
    assert_eq!(
        audit_model.independent_web_evidence_cited,
        Vec::<String>::new()
    );

    // 4. Genuine citations to [S1] (late exception) and [S2] (saved web) PASS support and coverage.
    let grounded = "Above 2000 meters elevation, standard grading permits are prohibited unless a seasonal permafrost mitigation waiver is granted by the Alpine Board [S1]. Coastal municipalities enforce a 30-meter marine bluff setback for shoreline erosion control [S2].\n";
    let audit_ok = verify_draft_citation_support(layout.work_dir(), grounded, &sources);
    assert!(audit_ok.all_cited_claims_supported());
    assert_eq!(audit_ok.supported_claims, 2);
    assert_eq!(
        audit_ok.independent_evidence_cited,
        vec!["S1".to_owned(), "S2".to_owned()]
    );
    assert_eq!(
        audit_ok.independent_web_evidence_cited,
        vec!["S2".to_owned()]
    );

    let _ = fs::remove_dir_all(data.root());
}

struct SpyWebFetcher {
    calls: AtomicUsize,
}

impl WebEvidenceFetcher for SpyWebFetcher {
    fn fetch(&self, req: &WebFetchRequest) -> Result<FetchedWebDoc, SourceError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(FetchedWebDoc {
            title: "Alpine Board Bulletin".into(),
            resolved_url: req.url.clone(),
            content: "Seasonal permafrost mitigation waivers expire on October 15 each year."
                .into(),
        })
    }
}

#[test]
fn authorized_web_fetch_enforces_opt_in_host_allowlist_and_private_context_boundary() {
    let data = temp_data_dir("web-policy");
    let layout = data.job("scope-job").expect("job");
    layout.create_work_tree().expect("tree");

    let fetcher = SpyWebFetcher {
        calls: AtomicUsize::new(0),
    };
    let mut existing = Vec::new();
    let req = WebFetchRequest {
        url: "https://alpine-board.example.org/waiver-policy".into(),
        query_terms: vec!["permafrost waiver".into()],
        max_bytes: 8192,
    };

    // Default policy (disabled): refused with zero fetcher calls.
    let err = fetch_authorized_web_evidence(
        &layout,
        &WebFetchPolicy::default(),
        &fetcher,
        &req,
        &["PRIVATE_STUDENT_NAME"],
        &mut existing,
    )
    .expect_err("disabled policy must refuse");
    assert!(matches!(err, SourceError::WebFetchNotAuthorized { .. }));
    assert_eq!(fetcher.calls.load(Ordering::Relaxed), 0);

    // Enabled policy with narrow allowlist: unlisted host and private sentinel are both refused.
    let policy = WebFetchPolicy {
        enabled: true,
        allowed_hosts: vec!["alpine-board.example.org".into()],
        max_bytes: 16_384,
        allow_private_context: false,
    };
    let unlisted = WebFetchRequest {
        url: "https://unlisted.example.net/other".into(),
        query_terms: vec!["waiver".into()],
        max_bytes: 4096,
    };
    assert!(
        fetch_authorized_web_evidence(&layout, &policy, &fetcher, &unlisted, &[], &mut existing)
            .is_err()
    );
    let leaky = WebFetchRequest {
        url: "https://alpine-board.example.org/waiver-policy".into(),
        query_terms: vec!["PRIVATE_STUDENT_NAME".into()],
        max_bytes: 4096,
    };
    assert!(
        fetch_authorized_web_evidence(
            &layout,
            &policy,
            &fetcher,
            &leaky,
            &["PRIVATE_STUDENT_NAME"],
            &mut existing
        )
        .is_err()
    );
    assert_eq!(fetcher.calls.load(Ordering::Relaxed), 0);

    // Allowed host with clean narrow query succeeds as AuthorizedWebFetch.
    let rec = fetch_authorized_web_evidence(
        &layout,
        &policy,
        &fetcher,
        &req,
        &["PRIVATE_STUDENT_NAME"],
        &mut existing,
    )
    .expect("authorized fetch");
    assert_eq!(fetcher.calls.load(Ordering::Relaxed), 1);
    assert_eq!(rec.kind, SourceKind::AuthorizedWebFetch);
    assert!(rec.kind.is_independent_web_evidence());

    let _ = fs::remove_dir_all(data.root());
}

#[test]
fn offline_no_web_permission_and_scanned_unread_pdf_keep_gaps_visible() {
    let data = temp_data_dir("offline-gaps");
    fs::create_dir_all(data.root()).expect("mkdir");
    let scanned_pdf = data.root().join("scanned-chapter.pdf");
    fs::write(&scanned_pdf, b"%PDF-1.4\n%image-only-scan\n").expect("write pdf");
    let profile = Profile {
        id: "offline".into(),
        name: "Sam".into(),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "offline-gaps".into(),
            sources: vec![
                IntakeSource::PastedText {
                    label: "prompt.txt".into(),
                    content: "Write a 200 word summary of the attached scanned chapter.\n1. Summarize key findings.\n".into(),
                },
                IntakeSource::UnreadFile {
                    path: scanned_pdf,
                    kind: UnreadSourceKind::ScannedPdf,
                },
                IntakeSource::UnfetchedLink("https://alpine-board.example.org/waiver-policy".into()),
            ],
            explicit_date: Some("2026-12-15".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 15,
            },
        },
    )
    .expect("offline intake");
    let fields: Vec<&str> = intake
        .requirements
        .open_gaps
        .iter()
        .map(|g| g.field.as_str())
        .collect();
    assert!(fields.contains(&"unread_source"));
    assert!(fields.contains(&"unfetched_link"));

    fs::write(
        intake.layout.draft_dir().join("full-draft.md"),
        "## Summary\n\nAwaiting readable text for the scanned chapter and unfetched link.\n",
    )
    .expect("write placeholder");
    let delivery = run_voice_and_deliver(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        None,
        0,
        &VoiceOptions::default(),
    )
    .expect("deliver");
    let handoff = fs::read_to_string(&delivery.handoff_path).expect("handoff");
    assert!(handoff.contains("unread_source"));
    assert!(handoff.contains("unfetched_link"));

    let _ = fs::remove_dir_all(data.root());
}
