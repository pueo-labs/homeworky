//! Wave 4 Stage 2 (Sources and Research) tests:
//! - Three sample assignments across two profile levels (grade-2 and grade-10)
//! - Provided readings into `research/` and `sources.jsonl`
//! - Nemalo hit-and-miss fixture (opt-in only, off by default)
//! - Authorized user-supplied transcripts with lesson URL + Khan Academy attribution
//! - Every cited source resolves to `sources.jsonl`; uncited claims marked `[unsourced]`
//! - Scraping Khan Academy or `YouTube` is explicitly refused

use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::cli;
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky::routes::{
    BillingPool, ModelReply, ModelRequest, RouteAdapter, RouteError, RouteKind,
};
use homeworky::sources::{
    AuthorizedTranscript, NemaloBackend, NemaloHit, ProvidedReading, ResearchRequest, SourceError,
    SourceKind, UNSOURCED_MARKER, extract_cited_source_ids, mark_unsourced_claims,
    read_source_records, refuse_video_scrape, run_research_stage,
};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> (PathBuf, DataDir) {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let root = env::temp_dir().join(format!("homeworky-w4-{label}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data = DataDir::new(&root);
    (root, data)
}

struct FakeNemalo {
    books: HashMap<String, NemaloHit>,
}

impl NemaloBackend for FakeNemalo {
    fn lookup_bounded(
        &self,
        query: &str,
        max_bytes: usize,
    ) -> Result<Option<NemaloHit>, SourceError> {
        let Some(hit) = self.books.get(query) else {
            return Ok(None);
        };
        let mut bounded = hit.clone();
        if bounded.excerpt.len() > max_bytes {
            bounded.excerpt.truncate(max_bytes);
        }
        Ok(Some(bounded))
    }
}

struct StubRoute {
    id: &'static str,
    reply_text: String,
    refuse: bool,
}

impl RouteAdapter for StubRoute {
    fn id(&self) -> &'static str {
        self.id
    }

    fn kind(&self) -> RouteKind {
        RouteKind::LocalOpenAi
    }

    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }

    fn call(&self, req: &ModelRequest) -> Result<ModelReply, RouteError> {
        if self.refuse {
            return Err(RouteError::Refusal {
                host: "127.0.0.1:11434".into(),
                model: req.model.clone(),
                reason: "planted policy refusal".into(),
            });
        }
        Ok(ModelReply {
            text: format!(
                "Pitch note: {}\n{}",
                req.system.lines().next().unwrap_or(""),
                self.reply_text
            ),
            host: "127.0.0.1:11434".into(),
            model: req.model.clone(),
            prompt_tokens: Some(120),
            completion_tokens: Some(80),
            finish_reason: Some("stop".into()),
        })
    }
}

fn make_profile(id: &str, level: EducationLevel) -> Profile {
    Profile {
        id: id.into(),
        name: "Morgan".into(),
        level,
        language: "en".into(),
        locale: "en-US".into(),
        culture: "US".into(),
        course: Some("General".into()),
        ..Profile::default()
    }
}

#[test]
fn wave4_essay_nemalo_hit_miss_transcript_and_unsourced_marker() {
    let (root, data) = temp_dir("exit-essay");
    fs::create_dir_all(&root).expect("root");

    let reading_a = root.join("history_ch9.txt");
    fs::write(
        &reading_a,
        "Britain's coalfields lay close to rivers and canals, lowering fuel transport costs by 1780.",
    )
    .expect("reading a");

    let mut books = HashMap::new();
    books.insert(
        "Industrial Revolution".into(),
        NemaloHit {
            title: "Coal and Steam in Early Britain".into(),
            asset_id: "sha256:abc123".into(),
            excerpt: "Shallow seams near Newcastle enabled rapid steam pump adoption.".into(),
            unit: 2,
            evidence_ref: None,
            gap_count: 0,
            citation_meta: None,
        },
    );
    let nemalo = FakeNemalo { books };

    let route = StubRoute {
        id: "local-openai",
        reply_text: "Coal lowered transport costs dramatically [S1].\nShallow seams helped steam pumps spread [S2].\nEvery factory doubled output overnight without evidence.".into(),
        refuse: false,
    };

    let p10 = make_profile("g10", EducationLevel::Grade(10));
    let in1 = run_intake(
        &data,
        &p10,
        &IntakeRequest {
            job_id: "assign-1-essay".into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt".into(),
                content:
                    "Write an essay of 700 words about early coal and steam.\n1. Explain geography."
                        .into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 7,
            },
        },
    )
    .expect("intake 1");

    let res1 = run_research_stage(
        &in1.layout,
        &in1.requirements,
        &in1.profile_bind,
        &ResearchRequest {
            readings: vec![ProvidedReading {
                title: "Modern World History Ch. 9".into(),
                path: reading_a,
            }],
            transcripts: vec![AuthorizedTranscript {
                title: "Industrial Revolution Overview".into(),
                lesson_url: "https://www.khanacademy.org/humanities/world-history/industrial-rev"
                    .into(),
                text:
                    "Transcript supplied by user: coal power replaced waterwheels in urban mills."
                        .into(),
            }],
            nemalo_queries: vec!["Industrial Revolution".into(), "Missing Textbook".into()],
            nemalo_enabled: true,
            nemalo: Some(&nemalo),
            routes: vec![(&route, "qwen3.6:27b".into())],
        },
    )
    .expect("research 1");

    assert_eq!(res1.nemalo_hits, 1);
    assert_eq!(res1.nemalo_misses, 1);
    assert_eq!(res1.sources.len(), 4);
    assert_eq!(res1.transcript_files.len(), 1);
    let tr_text = fs::read_to_string(&res1.transcript_files[0]).expect("read transcript");
    assert!(tr_text.contains("khanacademy.org"));
    assert!(tr_text.contains("CC BY-NC-SA"));

    let route_doc = fs::read_to_string(
        in1.layout
            .work_dir()
            .join("research/route-01-local-openai.md"),
    )
    .expect("read route doc");
    assert!(route_doc.contains("[S1]"));
    assert!(route_doc.contains("[S2]"));
    assert!(route_doc.contains("without evidence. [unsourced]"));

    let cited = extract_cited_source_ids(&route_doc);
    let stored = read_source_records(&in1.layout.sources_path()).expect("read sources.jsonl");
    for cid in cited {
        assert!(
            stored.iter().any(|r| r.id == cid),
            "every cited source {cid} must exist in sources.jsonl"
        );
    }
    let _ = fs::remove_dir_all(&root);
}

fn quick_intake(
    data: &DataDir,
    profile: &Profile,
    job_id: &str,
    content: &str,
) -> homeworky::intake::IntakeResult {
    run_intake(
        data,
        profile,
        &IntakeRequest {
            job_id: job_id.into(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt".into(),
                content: content.into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 7,
            },
        },
    )
    .expect("intake succeeds")
}

#[test]
fn wave4_grade2_math_and_grade10_book_report_and_nemalo_off_by_default() {
    let (root, data) = temp_dir("exit-two-levels");
    fs::create_dir_all(&root).expect("root");
    let reading_b = root.join("math_notes.txt");
    fs::write(
        &reading_b,
        "Place value groups ones into tens: 10 ones make 1 ten.",
    )
    .expect("b");
    let reading_c = root.join("giver_excerpt.txt");
    fs::write(&reading_c, "Jonas noticed the apple changed in midair.").expect("c");

    let mut books = HashMap::new();
    books.insert(
        "Industrial Revolution".into(),
        NemaloHit {
            title: "Coal and Steam".into(),
            asset_id: "sha256:abc123".into(),
            excerpt: "Shallow seams.".into(),
            unit: 2,
            evidence_ref: None,
            gap_count: 0,
            citation_meta: None,
        },
    );
    let nemalo = FakeNemalo { books };
    let route = StubRoute {
        id: "local-openai",
        reply_text: "Grounded observation [S1].".into(),
        refuse: false,
    };

    let p2 = make_profile("g2", EducationLevel::Grade(2));
    let in2 = quick_intake(
        &data,
        &p2,
        "assign-2-math",
        "Complete the worksheet.\n1. Add 14 + 9 = ____",
    );
    let res2 = run_research_stage(
        &in2.layout,
        &in2.requirements,
        &in2.profile_bind,
        &ResearchRequest {
            readings: vec![ProvidedReading {
                title: "Place Value Sheet".into(),
                path: reading_b,
            }],
            transcripts: vec![],
            nemalo_queries: vec!["Industrial Revolution".into()],
            nemalo_enabled: false,
            nemalo: Some(&nemalo),
            routes: vec![(&route, "gemma4:e2b".into())],
        },
    )
    .expect("research 2");
    assert_eq!(res2.nemalo_hits, 0, "Nemalo must stay off unless enabled");
    assert_eq!(res2.sources.len(), 2);

    let p10 = make_profile("g10", EducationLevel::Grade(10));
    let in3 = quick_intake(
        &data,
        &p10,
        "assign-3-book",
        "Write a book report on The Giver.\n1. Discuss memory.",
    );
    let res3 = run_research_stage(
        &in3.layout,
        &in3.requirements,
        &in3.profile_bind,
        &ResearchRequest {
            readings: vec![ProvidedReading {
                title: "The Giver Excerpt".into(),
                path: reading_c,
            }],
            transcripts: vec![],
            nemalo_queries: vec![],
            nemalo_enabled: false,
            nemalo: None,
            routes: vec![(&route, "gemma4:26b".into())],
        },
    )
    .expect("research 3");
    assert_eq!(res3.sources[0].kind, SourceKind::ProvidedReading);
    assert_eq!(res3.sources[1].kind, SourceKind::ModelResearch);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn video_scraping_is_strictly_refused_via_api_and_cli() {
    let ka = refuse_video_scrape("https://www.khanacademy.org/math/algebra/lesson-1")
        .expect_err("Khan Academy scrape must be refused");
    assert!(matches!(ka, SourceError::ScrapeRefused { .. }));
    assert!(ka.to_string().contains("Khan Academy"));

    let yt = refuse_video_scrape("https://www.youtube.com/watch?v=dQw4w9WgXcQ")
        .expect_err("YouTube scrape must be refused");
    assert!(matches!(yt, SourceError::ScrapeRefused { .. }));
    assert!(yt.to_string().contains("YouTube"));

    let (root, data) = temp_dir("cli-research");
    let dd = root.to_string_lossy().into_owned();
    let p10 = make_profile("g10", EducationLevel::Grade(10));
    ProfileStore::new(&data).save(&p10).expect("save profile");
    let _ = run_intake(
        &data,
        &p10,
        &IntakeRequest {
            job_id: "cli-res-1".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p".into(),
                content: "Write an essay of 400 words.".into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 7,
            },
        },
    )
    .expect("intake");

    let args: Vec<String> = [
        "--data-dir",
        &dd,
        "research",
        "--job",
        "cli-res-1",
        "--scrape-url",
        "https://www.youtube.com/watch?v=abc",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    let mut stdin = Cursor::new(Vec::<u8>::new());
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = cli::run(&args, &mut stdin, &mut stdout, &mut stderr);
    assert_eq!(code, 2);
    assert!(String::from_utf8_lossy(&stderr).contains("never scrapes YouTube"));

    let annotated = mark_unsourced_claims(
        "# Heading\nBacked fact [S1].\nUnbacked fact.\nTutor slip [judgment].",
        &["S1"],
    );
    assert!(annotated.contains("# Heading\n"));
    assert!(annotated.contains("Backed fact [S1].\n"));
    assert!(annotated.contains(&format!("Unbacked fact. {UNSOURCED_MARKER}")));
    assert!(annotated.contains("Tutor slip [judgment]."));
    assert!(!annotated.contains("[judgment]. [unsourced]"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn research_records_terminal_refusal_without_reroute() {
    let (root, data) = temp_dir("refusal");
    let p10 = make_profile("g10", EducationLevel::Grade(10));
    let intake = run_intake(
        &data,
        &p10,
        &IntakeRequest {
            job_id: "refuse-job".into(),
            sources: vec![IntakeSource::PastedText {
                label: "p".into(),
                content: "Write an essay of 500 words.".into(),
            }],
            explicit_date: None,
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 7,
            },
        },
    )
    .expect("intake");

    let refusing_route = StubRoute {
        id: "claude",
        reply_text: String::new(),
        refuse: true,
    };
    let backup_route = StubRoute {
        id: "local-openai",
        reply_text: "Should never run".into(),
        refuse: false,
    };

    let err = run_research_stage(
        &intake.layout,
        &intake.requirements,
        &intake.profile_bind,
        &ResearchRequest {
            readings: vec![],
            transcripts: vec![],
            nemalo_queries: vec![],
            nemalo_enabled: false,
            nemalo: None,
            routes: vec![
                (&refusing_route, "claude-sonnet".into()),
                (&backup_route, "gemma4:e2b".into()),
            ],
        },
    )
    .expect_err("refusal must terminate stage immediately");
    assert!(matches!(err, SourceError::RouteRefusal { .. }));
    assert!(
        !intake
            .layout
            .work_dir()
            .join("research/route-02-local-openai.md")
            .exists(),
        "must NEVER auto-reroute after a refusal"
    );

    let ledger = fs::read_to_string(intake.layout.ledger_path()).expect("read ledger");
    assert!(ledger.contains("\"outcome\":\"refusal\""));

    let _ = fs::remove_dir_all(&root);
}
