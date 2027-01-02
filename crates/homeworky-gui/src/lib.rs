//! Pure native cross-platform desktop app (`homeworky-gui`) over the local `homeworky`
//! engine using Slint (zero Electron, zero webview, built-in `AccessKit` accessibility).

#![allow(clippy::missing_errors_doc)]

pub mod appearance;
pub mod buddies;
pub mod markdown;
pub mod voice;
pub mod workspace;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use homeworky::courses::{CourseContext, CourseMaterialRole, CourseStore, attach_course_to_job};
use homeworky::deliver::{
    ExecutionMode, PipelinePolicyConfig, PipelineRunOptions, VoiceOptions,
    run_pipeline_with_policy_and_progress, run_retune,
};
use homeworky::fun::{BuddyMood, FunTone, StudyBuddy, quiz_feedback_line, render_local_meme_card};
use homeworky::intake::{IntakeRequest, run_intake};
use homeworky::paths::{DataDir, write_atomic};
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky::quiz::{AnswerGrade, grade_response};
use homeworky::read_aloud::{ReadSlice, build_read_aloud_script, detect_local_tts, speak_local};
use homeworky::retention::Config;
use homeworky::schema::Requirements;
use homeworky::tutor::{
    TutorIntent, TutorNotePreview, TutorNoteStore, TutorPresentation, TutorSession,
};
use homeworky_docs::ocr::detect_local_tesseract;
use homeworky_routes::{enrich_study_guide_if_valid, resolve_full_route_adapter_for_job};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::buddies::{BuddyController, BuddyPose, BuddySpriteCache};
use crate::markdown::parse_markdown_blocks;
use crate::workspace::{
    GuiJob, RouteSnapshot, StagedFile, add_document_to_course, build_intake_sources_with_vision,
    classify_dropped_path, copy_text_to_clipboard, export_job_docx, format_cents_usd,
    ingest_staged_readings, load_buddy_reduced_motion_from_config, load_courses, load_jobs,
    load_profiles, load_study_buddy_from_config, load_ui_palette_from_config,
    load_ui_prefs_from_config, open_folder_in_os, pick_homework_files_native,
    probe_routes_snapshot, route_policy_notice, save_buddy_reduced_motion_to_config,
    save_question_answer, save_route_settings_to_config, save_study_buddy_to_config,
    save_ui_palette_to_config, save_ui_prefs_to_config, set_route_opt_in, slice_study_guide,
    suggest_job_id, toggle_job_pin,
};

thread_local! {
    static UI_BUDDY_SPRITES: BuddySpriteCache = BuddySpriteCache::load_embedded();
    static HEADLESS_SOFTWARE_WINDOW: Rc<slint::platform::software_renderer::MinimalSoftwareWindow> = {
        use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};

        struct SoftwarePlatform {
            window: Rc<MinimalSoftwareWindow>,
        }

        impl slint::platform::Platform for SoftwarePlatform {
            fn create_window_adapter(
                &self,
            ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
                Ok(self.window.clone())
            }
        }

        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        window.set_size(slint::PhysicalSize::new(1280, 800));
        let _ = slint::platform::set_platform(Box::new(SoftwarePlatform {
            window: window.clone(),
        }));
        window
    };
}

/// Returns the thread-local headless Slint software window, registering the
/// software platform on first use so repeated headless renders on the same
/// thread always draw into the active window adapter.
#[must_use]
pub fn headless_software_window() -> Rc<slint::platform::software_renderer::MinimalSoftwareWindow> {
    HEADLESS_SOFTWARE_WINDOW.with(Rc::clone)
}

#[allow(missing_docs)]
mod slint_ui {
    slint::include_modules!();
}

pub use slint_ui::{
    CourseOptionRow, JobRow, MainWindow, MdBlock, OpenQuestionRow, ProfileRow, RouteRow,
    StagedFileRow, StudioTheme,
};

/// Mutable controller state backing the Slint `MainWindow`.
#[derive(Clone, Debug)]
pub struct GuiState {
    /// Bound homeworky data directory.
    pub data_dir: DataDir,
    /// Loaded jobs snapshot.
    pub jobs: Vec<GuiJob>,
    /// Case-insensitive sidebar search filter query.
    pub job_filter: String,
    /// Selected job index into `jobs`.
    pub selected_job: usize,
    /// Loaded personal profiles.
    pub profiles: Vec<Profile>,
    /// Loaded local per-class context libraries (`<data-dir>/courses/`).
    pub courses: Vec<CourseContext>,
    /// Selected class index in the Class Context Studio (`workspace-mode == 4`).
    pub selected_course: usize,
    /// Selected profile index in the Profile & Style editor.
    pub selected_profile: usize,
    /// Pending level advancement awaiting explicit confirmation.
    pub pending_advance: Option<(String, EducationLevel)>,
    /// Pending opt-in route awaiting explicit vendor policy acceptance.
    pub pending_policy_route: Option<String>,
    /// Local route discovery snapshot.
    pub route_snapshot: RouteSnapshot,
    /// Files dropped or attached for a new assignment.
    pub staged_files: Vec<StagedFile>,
    /// Whether local `tesseract` is installed on `PATH`.
    pub tesseract_available: bool,
    /// Opt-in flag to run offline `tesseract` OCR on scanned PDFs/images during intake.
    pub use_local_ocr: bool,
    /// Saved UI theme preference (`0`=System, `1`=Light, `2`=Dark).
    pub theme_mode: i32,
    /// Saved optional reading palette preference (`0`=Studio, `1`=Paper & Ink).
    pub palette_mode: i32,
    /// Study guide slice (`0`=2 min, `1`=15 min, `2`=Full).
    pub guide_slice: usize,
    /// Currently expanded inline disclosure IDs inside the Study Guide view.
    pub expanded_disclosures: HashSet<i32>,
    /// Active Quiz Me question index.
    pub quiz_index: usize,
    /// Active Quiz Me tone.
    pub tone: FunTone,
    /// Optional animated Study Buddy character (`Off` by default).
    pub study_buddy: StudyBuddy,
    /// Presentation-only Study Buddy animation & pose controller (never mutates job/tutor state).
    pub buddy_controller: BuddyController,
    /// Number of clicks/pokes on the Study Buddy card to cycle quips.
    pub buddy_clicks: usize,
    /// Consecutive correct answers in current Quiz Me session.
    pub combo: usize,
    /// Set of `(job_index, quiz_index)` already awarded combo credit.
    pub scored_questions: HashSet<(usize, usize)>,
    /// Guard preventing overlapping Read Aloud threads.
    pub tts_busy: Arc<AtomicBool>,
    /// Guard preventing overlapping pipeline cooking threads.
    pub cooking_busy: Arc<AtomicBool>,
    /// Active optional Study Buddy tutor session for the currently open Study Guide.
    pub tutor_session: Option<TutorSession>,
    /// Rendered transcript lines for the active Study Buddy tutor drawer.
    pub tutor_transcript: Vec<String>,
    /// Unsaved preview shown when the learner clicks Preview & save note.
    pub tutor_pending_preview: Option<TutorNotePreview>,
    /// Push to talk: microphone, speech tool and the transcript being checked.
    pub voice: voice::VoiceDesk,
}

impl GuiState {
    /// Loads state from `data_dir` using the shared `homeworky` engine.
    #[must_use]
    pub fn load(data_dir: DataDir) -> Self {
        let jobs = load_jobs(&data_dir);
        let selected_job = jobs
            .iter()
            .position(|j| j.completed_stages >= 9)
            .unwrap_or(0);
        let profiles = load_profiles(&data_dir);
        let courses = load_courses(&data_dir);
        let route_snapshot = probe_routes_snapshot(&data_dir);
        let (theme_mode, tone_idx) = load_ui_prefs_from_config(&data_dir);
        let palette_mode = load_ui_palette_from_config(&data_dir);
        let study_buddy = load_study_buddy_from_config(&data_dir);
        let reduced_motion = load_buddy_reduced_motion_from_config(&data_dir);
        let buddy_controller = BuddyController::new(study_buddy, reduced_motion);
        let tone = match tone_idx {
            0 => FunTone::Plain,
            2 => FunTone::Hype,
            3 => FunTone::Unhinged,
            _ => FunTone::Chill,
        };
        let tesseract_available = detect_local_tesseract().is_some();
        Self {
            data_dir,
            jobs,
            job_filter: String::new(),
            selected_job,
            profiles,
            courses,
            selected_course: 0,
            selected_profile: 0,
            pending_advance: None,
            pending_policy_route: None,
            route_snapshot,
            staged_files: Vec::new(),
            tesseract_available,
            use_local_ocr: false,
            theme_mode,
            palette_mode,
            guide_slice: 1,
            expanded_disclosures: HashSet::new(),
            quiz_index: 0,
            tone,
            study_buddy,
            buddy_controller,
            buddy_clicks: 0,
            combo: 0,
            scored_questions: HashSet::new(),
            tts_busy: Arc::new(AtomicBool::new(false)),
            cooking_busy: Arc::new(AtomicBool::new(false)),
            tutor_session: None,
            tutor_transcript: Vec::new(),
            tutor_pending_preview: None,
            voice: voice::VoiceDesk::default(),
        }
    }

    /// Returns indices into `self.jobs` matching the current sidebar filter query.
    #[must_use]
    pub fn filtered_job_indices(&self) -> Vec<usize> {
        let q = self.job_filter.trim().to_ascii_lowercase();
        if q.is_empty() {
            return (0..self.jobs.len()).collect();
        }
        self.jobs
            .iter()
            .enumerate()
            .filter(|(_, j)| {
                j.job_id.to_ascii_lowercase().contains(&q)
                    || j.title.to_ascii_lowercase().contains(&q)
                    || j.course
                        .as_deref()
                        .is_some_and(|c| c.to_ascii_lowercase().contains(&q))
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Reloads jobs and profiles from disk while trying to preserve selection by ID.
    pub fn reload_workspace(&mut self, select_job_id: Option<&str>) {
        let prev_job_id = select_job_id
            .map(str::to_owned)
            .or_else(|| self.jobs.get(self.selected_job).map(|j| j.job_id.clone()));
        let prev_profile_id = self
            .profiles
            .get(self.selected_profile)
            .map(|p| p.id.clone());
        let prev_course_id = self.courses.get(self.selected_course).map(|c| c.id.clone());

        self.jobs = load_jobs(&self.data_dir);
        self.selected_job = prev_job_id
            .as_deref()
            .and_then(|id| self.jobs.iter().position(|j| j.job_id == id))
            .unwrap_or_else(|| {
                self.jobs
                    .iter()
                    .position(|j| j.completed_stages >= 9)
                    .unwrap_or(0)
            });

        self.profiles = load_profiles(&self.data_dir);
        self.courses = load_courses(&self.data_dir);
        self.selected_profile = prev_profile_id
            .as_deref()
            .and_then(|id| self.profiles.iter().position(|p| p.id == id))
            .unwrap_or(0);
        self.selected_course = prev_course_id
            .as_deref()
            .and_then(|id| self.courses.iter().position(|c| c.id == id))
            .unwrap_or(0);
    }

    /// Stages one or more dropped or attached local file paths and returns a status summary.
    pub fn handle_dropped_paths(&mut self, paths: &[PathBuf]) -> String {
        let mut added = 0usize;
        let mut errors = Vec::new();
        for path in paths {
            if self.staged_files.iter().any(|f| f.path == *path) {
                continue;
            }
            match classify_dropped_path(path) {
                Ok(file) => {
                    self.staged_files.push(file);
                    added += 1;
                }
                Err(err) => errors.push(err),
            }
        }
        if !errors.is_empty() && added == 0 {
            return errors.join("; ");
        }
        if added == 0 {
            "File already attached.".into()
        } else if errors.is_empty() {
            format!(
                "Attached {added} file(s). Ready to start drafting ({} total).",
                self.staged_files.len()
            )
        } else {
            format!("Attached {added} file(s); skipped: {}", errors.join("; "))
        }
    }

    /// Refreshes all bound `MainWindow` properties from the current state.
    pub fn sync_to_window(&mut self, win: &MainWindow) {
        win.set_app_version(SharedString::from(env!("CARGO_PKG_VERSION")));
        win.set_theme_mode(self.theme_mode);
        win.set_palette_mode(self.palette_mode);
        win.set_saved_palette_mode(self.palette_mode);
        let tone_idx = match self.tone {
            FunTone::Plain => 0,
            FunTone::Chill => 1,
            FunTone::Hype => 2,
            FunTone::Unhinged => 3,
        };
        win.set_tone_mode(tone_idx);
        win.set_tesseract_available(self.tesseract_available);
        win.set_use_local_ocr(self.use_local_ocr);
        self.sync_jobs_sidebar(win);
        self.sync_active_job(win);
        self.sync_staged_files(win);
        self.sync_profiles_to_window(win);
        self.sync_courses_to_window(win);
        self.sync_routes_to_window(win);
        self.sync_study_buddy_to_window(win);
    }

    /// Computes the current workspace mood for the optional Study Buddy.
    #[must_use]
    pub fn buddy_mood(&self, is_cooking: bool) -> BuddyMood {
        if is_cooking {
            return BuddyMood::Cooking;
        }
        let Some(job) = self.jobs.get(self.selected_job) else {
            return BuddyMood::Idle;
        };
        if job.has_refusal {
            BuddyMood::NeedsAttention
        } else if job.open_questions.iter().any(|q| q.answer.is_none()) {
            BuddyMood::WaitingOnQuestion
        } else if job.completed_stages >= 9 {
            BuddyMood::Delivered
        } else {
            BuddyMood::Idle
        }
    }

    /// Syncs the optional Study Buddy pixel-art sprite, accessible status, picker previews,
    /// and contextual quip to `MainWindow`. Presentation-only; never mutates job/tutor state.
    pub fn sync_study_buddy_to_window(&mut self, win: &MainWindow) {
        let mood = self.buddy_mood(win.get_is_cooking());
        self.buddy_controller.set_buddy(self.study_buddy);
        self.buddy_controller.set_mood(mood);
        let pose = self.buddy_controller.active_pose();

        win.set_study_buddy_id(self.study_buddy.index());
        win.set_study_buddy_name(SharedString::from(self.study_buddy.display_name()));
        win.set_study_buddy_status(SharedString::from(self.buddy_controller.status_badge()));
        win.set_study_buddy_reduced_motion(self.buddy_controller.reduced_motion());
        win.set_study_buddy_a11y_label(SharedString::from(
            self.buddy_controller.accessible_label(),
        ));
        win.set_study_buddy_quip(SharedString::from(self.study_buddy.quip(
            mood,
            self.tone,
            self.buddy_clicks,
        )));

        UI_BUDDY_SPRITES.with(|cache| {
            if let Some(img) = cache.image_for(self.study_buddy, pose) {
                win.set_study_buddy_sprite(img);
                win.set_study_buddy_has_sprite(true);
            } else {
                win.set_study_buddy_has_sprite(false);
            }
            if !win.get_buddy_has_previews()
                && let (Some(p), Some(b), Some(n), Some(k)) = (
                    cache.image_for(StudyBuddy::Pip, BuddyPose::Idle),
                    cache.image_for(StudyBuddy::Byte, BuddyPose::Idle),
                    cache.image_for(StudyBuddy::Nibble, BuddyPose::Idle),
                    cache.image_for(StudyBuddy::Kitsune, BuddyPose::Idle),
                )
            {
                win.set_buddy_preview_pip(p);
                win.set_buddy_preview_byte(b);
                win.set_buddy_preview_nibble(n);
                win.set_buddy_preview_kitsune(k);
                win.set_buddy_has_previews(true);
            }
        });
    }

    fn sync_courses_to_window(&self, win: &MainWindow) {
        let rows: Vec<CourseOptionRow> = self
            .courses
            .iter()
            .map(|c| {
                let prefix = c
                    .academic_year
                    .as_deref()
                    .map_or_else(String::new, |y| format!("{y} - "));
                CourseOptionRow {
                    id: SharedString::from(&c.id),
                    label: SharedString::from(format!(
                        "{prefix}{} ({} docs)",
                        c.title,
                        c.materials.len()
                    )),
                }
            })
            .collect();
        win.set_available_courses(ModelRc::new(VecModel::from(rows)));
        self.sync_course_editor_to_window(win);
    }

    /// Syncs the selected class context fields, materials, and history to `MainWindow`.
    pub fn sync_course_editor_to_window(&self, win: &MainWindow) {
        win.set_selected_course_index(i32::try_from(self.selected_course).unwrap_or(0));
        if let Some(course) = self.courses.get(self.selected_course) {
            win.set_course_edit_id(SharedString::from(&course.id));
            win.set_course_edit_title(SharedString::from(&course.title));
            win.set_course_edit_instructor(SharedString::from(
                course.instructor.as_deref().unwrap_or(""),
            ));
            win.set_course_edit_year(SharedString::from(
                course.academic_year.as_deref().unwrap_or(""),
            ));
            win.set_course_edit_term(SharedString::from(course.term.as_deref().unwrap_or("")));
            win.set_course_edit_style(SharedString::from(
                course.default_style_guide.as_deref().unwrap_or(""),
            ));
            win.set_course_edit_notes(SharedString::from(
                course.syllabus_notes.as_deref().unwrap_or(""),
            ));
            let superseded_ids: std::collections::HashSet<String> = course
                .materials
                .iter()
                .filter_map(|m| {
                    m.replaces
                        .as_ref()
                        .filter(|r| !r.eq_ignore_ascii_case(&m.id))
                        .map(|r| r.to_ascii_uppercase())
                })
                .collect();
            let mats: Vec<SharedString> = course
                .materials
                .iter()
                .map(|m| {
                    let suffix = if superseded_ids.contains(&m.id.to_ascii_uppercase()) {
                        " [superseded]".to_owned()
                    } else if let Some(ref rep) = m.replaces {
                        format!(" [replaces {rep}]")
                    } else {
                        String::new()
                    };
                    SharedString::from(format!(
                        "[{}] {} ({}){suffix}",
                        m.role.as_str(),
                        m.title,
                        m.id
                    ))
                })
                .collect();
            win.set_course_materials(ModelRc::new(VecModel::from(mats)));
            let hist: Vec<SharedString> = course
                .history
                .iter()
                .map(|h| SharedString::from(format!("{} - {}", h.job_id, h.title)))
                .collect();
            win.set_course_history(ModelRc::new(VecModel::from(hist)));
        } else {
            win.set_course_materials(ModelRc::new(VecModel::from(Vec::<SharedString>::new())));
            win.set_course_history(ModelRc::new(VecModel::from(Vec::<SharedString>::new())));
        }
    }

    fn sync_jobs_sidebar(&self, win: &MainWindow) {
        let filtered = self.filtered_job_indices();
        let rows: Vec<JobRow> = filtered
            .iter()
            .filter_map(|&idx| self.jobs.get(idx))
            .map(|j| {
                let (status_label, status_kind) = if j.has_refusal {
                    ("Refused".to_owned(), 2)
                } else if j.completed_stages >= 9 {
                    ("Ready".to_owned(), 0)
                } else {
                    (format!("{}/9", j.completed_stages), 1)
                };
                JobRow {
                    job_id: SharedString::from(&j.job_id),
                    title: SharedString::from(&j.title),
                    subtitle: SharedString::from(&j.profile_badge),
                    status_label: SharedString::from(status_label),
                    status_kind,
                    pinned: j.is_pinned,
                }
            })
            .collect();
        win.set_total_jobs_count(i32::try_from(self.jobs.len()).unwrap_or(0));
        win.set_jobs(ModelRc::new(VecModel::from(rows)));
        let visible_sel = filtered
            .iter()
            .position(|&idx| idx == self.selected_job)
            .map_or(-1, |pos| i32::try_from(pos).unwrap_or(0));
        win.set_selected_job_index(visible_sel);
    }

    fn sync_active_job(&self, win: &MainWindow) {
        win.set_guide_slice(i32::try_from(self.guide_slice).unwrap_or(1));
        if let Some(job) = self.jobs.get(self.selected_job) {
            self.sync_selected_job_details(win, job);
            self.sync_quiz_to_window(win, job);
        } else {
            Self::sync_empty_job_state(win);
        }
        self.sync_tutor_to_window(win);
    }

    fn sync_selected_job_details(&self, win: &MainWindow, job: &GuiJob) {
        let empty_disclosures = HashSet::new();
        win.set_active_job_title(SharedString::from(&job.title));
        let mut sub_parts = Vec::new();
        if let Some(course) = &job.course {
            sub_parts.push(course.clone());
        }
        sub_parts.push(job.profile_badge.clone());
        if !job.citation_support_line.is_empty() {
            sub_parts.push(job.citation_support_line.clone());
        }
        sub_parts.push(if job.has_refusal {
            "Halted by policy refusal".into()
        } else if job.completed_stages >= 9 {
            "Draft to review".into()
        } else {
            format!("Stage {}/9 saved", job.completed_stages)
        });
        win.set_active_job_subtitle(SharedString::from(sub_parts.join("  -  ")));
        win.set_active_job_output_hint(SharedString::from(format!("output/{}/", job.job_id)));
        win.set_active_job_complete(job.completed_stages >= 9);
        win.set_active_job_refused(job.has_refusal);
        win.set_active_job_pinned(job.is_pinned);

        let deliv_blocks = parse_markdown_blocks(&job.deliverable, &empty_disclosures);
        win.set_deliverable_blocks(ModelRc::new(VecModel::from(deliv_blocks)));

        let handoff_blocks = parse_markdown_blocks(&job.handoff, &empty_disclosures);
        win.set_handoff_blocks(ModelRc::new(VecModel::from(handoff_blocks)));

        let guide_slice_md = slice_study_guide(&job.study_guide, self.guide_slice);
        let guide_blocks = parse_markdown_blocks(guide_slice_md, &self.expanded_disclosures);
        win.set_guide_blocks(ModelRc::new(VecModel::from(guide_blocks)));

        win.set_active_job_level_line(SharedString::from(&job.effective_level_line));
        win.set_active_job_course_line(SharedString::from(&job.course_bind_line));
        win.set_active_job_route_context(SharedString::from(&job.route_context_summary));
        win.set_qa_summary_line(SharedString::from(&job.qa_summary));
        win.set_qa_sources_line(SharedString::from(&job.qa_sources));
        let sitems: Vec<SharedString> =
            job.qa_source_items.iter().map(SharedString::from).collect();
        win.set_qa_source_items(ModelRc::new(VecModel::from(sitems)));
        win.set_qa_receipt_summary(SharedString::from(&job.qa_receipt_summary));
        win.set_qa_citation_line(SharedString::from(&job.citation_support_line));
        win.set_qa_citation_ok(job.citation_support_ok);
        let cissues: Vec<SharedString> = job
            .citation_issue_lines
            .iter()
            .map(SharedString::from)
            .collect();
        win.set_qa_citation_issues(ModelRc::new(VecModel::from(cissues)));
        win.set_qa_check_first_line(SharedString::from(job.check_first.join("\n\n")));
        win.set_qa_claim_sheet_line(SharedString::from(&job.claim_check_line));
        let claim_rows: Vec<SharedString> = job
            .claim_check_items
            .iter()
            .map(SharedString::from)
            .collect();
        win.set_qa_claim_sheet_items(ModelRc::new(VecModel::from(claim_rows)));
        win.set_qa_harness_line(SharedString::from(&job.harness_session_line));
        win.set_qa_timing_line(SharedString::from(&job.timing_summary_line));
        win.set_qa_coherence_line(SharedString::from(&job.coherence_line));
        win.set_qa_conflict_line(SharedString::from(&job.conflict_resolution_line));
        win.set_qa_citations_export_line(SharedString::from(&job.citation_exports_line));
        win.set_qa_adaptive_line(SharedString::from(&job.adaptive_status_line));
        let alines: Vec<SharedString> = job
            .adaptive_decision_lines
            .iter()
            .map(SharedString::from)
            .collect();
        win.set_qa_adaptive_lines(ModelRc::new(VecModel::from(alines)));
        let rlines: Vec<SharedString> =
            job.qa_rubric_lines.iter().map(SharedString::from).collect();
        win.set_qa_rubric_lines(ModelRc::new(VecModel::from(rlines)));

        let qrows: Vec<OpenQuestionRow> = job
            .open_questions
            .iter()
            .map(|q| OpenQuestionRow {
                id: SharedString::from(&q.id),
                field: SharedString::from(&q.field),
                question: SharedString::from(&q.question),
                hint: SharedString::from(if q.choices.is_empty() {
                    q.context.clone()
                } else {
                    format!("Options: {}", q.choices.join(", "))
                }),
                answer: SharedString::from(q.answer.as_deref().unwrap_or("")),
            })
            .collect();
        if win.get_question_answer_id().is_empty()
            && let Some(first_unanswered) = job.open_questions.iter().find(|q| q.answer.is_none())
        {
            win.set_question_answer_id(SharedString::from(&first_unanswered.id));
        }
        win.set_open_questions(ModelRc::new(VecModel::from(qrows)));
    }

    fn sync_empty_job_state(win: &MainWindow) {
        let empty_disclosures = HashSet::new();
        win.set_active_job_title(SharedString::from("No assignments yet"));
        win.set_active_job_subtitle(SharedString::from(
            "Drop homework files anywhere or click + New Assignment to begin.",
        ));
        win.set_active_job_output_hint(SharedString::default());
        win.set_active_job_complete(false);
        win.set_active_job_refused(false);
        win.set_active_job_pinned(false);

        let empty_md = "# Welcome to homeworky\n\nDrop an assignment file (`.pdf`, `.docx`, `.odt`, `.md`, `.txt`, or a screenshot) anywhere on this window, or click **+ New Assignment** to browse or paste a prompt.\n\n## Personalize your workspace\n\nOpen **Profile & Style** in the sidebar to set your grade level, language, preferred style guide, writing preferences, and a brief note about yourself.\n\n_Deliverables are always drafts to review and edit in your own words._";
        win.set_deliverable_blocks(ModelRc::new(VecModel::from(parse_markdown_blocks(
            empty_md,
            &empty_disclosures,
        ))));
        win.set_handoff_blocks(ModelRc::new(VecModel::from(Vec::<MdBlock>::new())));
        win.set_guide_blocks(ModelRc::new(VecModel::from(Vec::<MdBlock>::new())));
        win.set_active_job_level_line(SharedString::from("Effective level: unspecified"));
        win.set_active_job_course_line(SharedString::default());
        win.set_active_job_route_context(SharedString::default());
        win.set_qa_summary_line(SharedString::from("No job selected."));
        win.set_qa_sources_line(SharedString::from("0 sources"));
        win.set_qa_source_items(ModelRc::new(VecModel::from(Vec::<SharedString>::new())));
        win.set_qa_receipt_summary(SharedString::default());
        win.set_qa_citation_line(SharedString::default());
        win.set_qa_citation_ok(true);
        win.set_qa_citation_issues(ModelRc::new(VecModel::from(Vec::<SharedString>::new())));
        win.set_qa_check_first_line(SharedString::default());
        win.set_qa_claim_sheet_line(SharedString::default());
        win.set_qa_claim_sheet_items(ModelRc::new(VecModel::from(Vec::<SharedString>::new())));
        win.set_qa_harness_line(SharedString::default());
        win.set_qa_timing_line(SharedString::default());
        win.set_qa_coherence_line(SharedString::default());
        win.set_qa_conflict_line(SharedString::default());
        win.set_qa_citations_export_line(SharedString::default());
        win.set_qa_adaptive_line(SharedString::default());
        win.set_qa_adaptive_lines(ModelRc::new(VecModel::from(Vec::<SharedString>::new())));
        win.set_qa_rubric_lines(ModelRc::new(VecModel::from(Vec::<SharedString>::new())));
        win.set_open_questions(ModelRc::new(VecModel::from(Vec::<OpenQuestionRow>::new())));
        win.set_quiz_progress(SharedString::from("Quiz Me"));
        win.set_quiz_banner(SharedString::default());
        win.set_quiz_prompt(SharedString::from(
            "Select a finished assignment to practice with optional Quiz Me questions.",
        ));
        win.set_quiz_answer(SharedString::default());
        win.set_quiz_feedback(SharedString::default());
        win.set_quiz_revealed(false);
    }

    fn sync_quiz_to_window(&self, win: &MainWindow, job: &GuiJob) {
        let Some(bank) = &job.quiz else {
            win.set_quiz_progress(SharedString::from("Quiz Me unavailable"));
            win.set_quiz_banner(SharedString::default());
            win.set_quiz_prompt(SharedString::from("Run Stage 1 intake first."));
            win.set_quiz_answer(SharedString::default());
            win.set_quiz_feedback(SharedString::default());
            win.set_quiz_revealed(false);
            return;
        };
        let total = bank.questions.len();
        let Some(q) = bank.questions.get(self.quiz_index) else {
            return;
        };
        win.set_quiz_progress(SharedString::from(format!(
            "Question {} of {}  -  {}  -  Tone: {}  -  Skip anytime",
            q.number,
            total,
            q.kind.as_str(),
            self.tone
        )));
        let raw_card = render_local_meme_card(
            self.tone,
            &job.level,
            "Optional practice round. Answers open any time.",
        );
        let clean_banner = format_quiz_banner_for_gui(&raw_card);
        win.set_quiz_banner(SharedString::from(clean_banner));
        win.set_quiz_prompt(SharedString::from(&q.prompt));
        win.set_quiz_answer(SharedString::from(format!(
            "Model answer: {}\nWhy: {} (Study guide: {})",
            q.expected_answer, q.explanation, q.lesson_ref
        )));
    }

    /// Syncs the optional Study Buddy tutor drawer state inside Study Guide tab to `MainWindow`.
    pub fn sync_tutor_to_window(&self, win: &MainWindow) {
        let presentation = TutorPresentation::from_buddy(self.study_buddy).label();
        win.set_tutor_presentation(SharedString::from(presentation));
        if let Some(session) = &self.tutor_session {
            win.set_tutor_open(true);
            win.set_tutor_approach(SharedString::from(session.approach().display_name()));
            win.set_tutor_resurface_banner(SharedString::from(
                session.resurface_banner().unwrap_or(""),
            ));
            win.set_tutor_stopped(session.is_stopped());
        } else {
            win.set_tutor_open(false);
            win.set_tutor_approach(SharedString::from("Number Line"));
            win.set_tutor_resurface_banner(SharedString::default());
            win.set_tutor_stopped(false);
        }
        let rows: Vec<SharedString> = self
            .tutor_transcript
            .iter()
            .map(SharedString::from)
            .collect();
        win.set_tutor_transcript(ModelRc::new(VecModel::from(rows)));
        win.set_tutor_save_preview(SharedString::from(
            self.tutor_pending_preview
                .as_ref()
                .map_or("", |p| p.summary_text.as_str()),
        ));
    }

    /// Syncs the staged drop-and-cook file list to `MainWindow`.
    pub fn sync_staged_files(&self, win: &MainWindow) {
        let rows: Vec<StagedFileRow> = self
            .staged_files
            .iter()
            .map(|f| StagedFileRow {
                name: SharedString::from(&f.name),
                kind_label: SharedString::from(&f.kind_label),
                role_label: SharedString::from(f.role.label()),
            })
            .collect();
        win.set_staged_files(ModelRc::new(VecModel::from(rows)));
    }

    /// Syncs saved profiles and the active profile editor fields to `MainWindow`.
    pub fn sync_profiles_to_window(&self, win: &MainWindow) {
        let rows: Vec<ProfileRow> = self
            .profiles
            .iter()
            .map(|p| {
                let mut parts = vec![p.level.as_canonical()];
                if let Some(loc) = p.location.as_deref().filter(|s| !s.trim().is_empty()) {
                    parts.push(loc.to_owned());
                } else if !p.locale.trim().is_empty() {
                    parts.push(p.locale.clone());
                }
                if let Some(sg) = &p.style_guide {
                    parts.push(sg.clone());
                }
                ProfileRow {
                    id: SharedString::from(&p.id),
                    name: SharedString::from(&p.name),
                    meta: SharedString::from(parts.join(" - ")),
                }
            })
            .collect();
        win.set_profiles(ModelRc::new(VecModel::from(rows)));
        win.set_selected_profile_index(i32::try_from(self.selected_profile).unwrap_or(0));

        if let Some(p) = self.profiles.get(self.selected_profile) {
            win.set_prof_id(SharedString::from(&p.id));
            win.set_prof_name(SharedString::from(&p.name));
            win.set_prof_level(SharedString::from(p.level.as_stored().unwrap_or_default()));
            win.set_prof_course(SharedString::from(p.course.as_deref().unwrap_or("")));
            win.set_prof_language(SharedString::from(&p.language));
            win.set_prof_location(SharedString::from(p.location.as_deref().unwrap_or("")));
            win.set_prof_locale(SharedString::from(&p.locale));
            win.set_prof_culture(SharedString::from(&p.culture));
            win.set_prof_style_guide(SharedString::from(p.style_guide.as_deref().unwrap_or("")));
            win.set_prof_writing_prefs(SharedString::from(
                p.writing_preferences.as_deref().unwrap_or(""),
            ));
            win.set_prof_about_me(SharedString::from(p.about_me.as_deref().unwrap_or("")));
            let pnotes: Vec<SharedString> =
                p.personal_notes.iter().map(SharedString::from).collect();
            win.set_prof_personal_notes(ModelRc::new(VecModel::from(pnotes)));
            let lpats: Vec<SharedString> =
                p.learning_patterns.iter().map(SharedString::from).collect();
            win.set_prof_learning_patterns(ModelRc::new(VecModel::from(lpats)));
            win.set_prof_validation_error(SharedString::default());
            if win.get_draft_profile_id().is_empty()
                || !self
                    .profiles
                    .iter()
                    .any(|pr| pr.id == win.get_draft_profile_id().as_str())
            {
                win.set_draft_profile_id(SharedString::from(&p.id));
            }
        }
        self.sync_draft_route_context_preview(win);
        win.set_prof_advance_pending(self.pending_advance.is_some());
        if let Some((ref id, ref next)) = self.pending_advance {
            win.set_prof_advance_proposal(SharedString::from(format!(
                "Advance profile '{id}' to '{}'?",
                next.as_canonical()
            )));
        } else {
            win.set_prof_advance_proposal(SharedString::default());
        }
    }

    /// Updates the live Route Context Disclosure preview shown in New Assignment.
    pub fn sync_draft_route_context_preview(&self, win: &MainWindow) {
        let profile_id = win.get_draft_profile_id();
        let override_raw = win.get_draft_level_override();
        let Some(profile) = self.profiles.iter().find(|p| p.id == profile_id.as_str()) else {
            win.set_draft_route_context_preview(SharedString::default());
            return;
        };
        let level_override = match EducationLevel::parse(override_raw.as_str()) {
            Ok(lvl) if !lvl.is_unspecified() => Some(lvl),
            Ok(_) => None,
            Err(err) => {
                win.set_draft_route_context_preview(SharedString::from(format!(
                    "Per-job level override error: {err}"
                )));
                return;
            }
        };
        let preview_bind = profile.bind(CivilDate::today_utc(), None, None, None, level_override);
        let summary = preview_bind.route_context_disclosure(None).summary_text();
        win.set_draft_route_context_preview(SharedString::from(summary));
    }

    fn sync_routes_to_window(&self, win: &MainWindow) {
        let rows: Vec<RouteRow> = self
            .route_snapshot
            .routes
            .iter()
            .map(|r| RouteRow {
                id: SharedString::from(&r.id),
                kind: SharedString::from(&r.kind),
                billing: SharedString::from(&r.billing),
                status: SharedString::from(&r.status),
                ready: r.ready,
                enabled: r.enabled,
                can_toggle: r.can_toggle,
                detail: SharedString::from(&r.detail),
                models: SharedString::from(&r.models),
            })
            .collect();
        win.set_routes(ModelRc::new(VecModel::from(rows)));
        win.set_local_endpoint_label(SharedString::from(&self.route_snapshot.local_endpoint));
        win.set_config_local_url(SharedString::from(&self.route_snapshot.local_endpoint));
        win.set_config_run_cap_usd(SharedString::from(format_cents_usd(
            self.route_snapshot.paid_cap_per_run_cents,
        )));
        win.set_config_week_cap_usd(SharedString::from(format_cents_usd(
            self.route_snapshot.paid_cap_per_week_cents,
        )));
        if let Some(route_id) = &self.pending_policy_route {
            win.set_pending_policy_route(SharedString::from(route_id));
            win.set_pending_policy_notice(SharedString::from(route_policy_notice(route_id)));
        } else {
            win.set_pending_policy_route(SharedString::default());
            win.set_pending_policy_notice(SharedString::default());
        }

        let runnable: Vec<SharedString> = self
            .route_snapshot
            .runnable_routes
            .iter()
            .map(SharedString::from)
            .collect();
        win.set_available_routes(ModelRc::new(VecModel::from(runnable)));
        let mut models_hint = self.route_snapshot.models_hint.clone();
        if let Some(model) = &self.route_snapshot.suggested_model {
            if let Some(tp) = homeworky::planner::observe_local_throughput(&self.data_dir, model) {
                use std::fmt::Write as _;
                if !models_hint.is_empty() {
                    models_hint.push_str(" | ");
                }
                let _ = write!(
                    models_hint,
                    "Observed speed: {:.1} tok/s (~{}s/call on {})",
                    tp.tokens_per_sec, tp.avg_secs_per_call, tp.model
                );
            }
            if win.get_draft_model_id().is_empty()
                || win.get_draft_model_id().as_str() == "local-model"
            {
                win.set_draft_model_id(SharedString::from(model));
            }
        }
        win.set_available_models_hint(SharedString::from(models_hint));
    }
}

fn format_quiz_banner_for_gui(ascii_card: &str) -> String {
    let parts: Vec<String> = ascii_card
        .lines()
        .map(str::trim)
        .filter(|line| !(line.is_empty() || line.starts_with('+') && line.ends_with('+')))
        .map(|line| {
            line.trim_matches('|')
                .trim()
                .trim_start_matches('[')
                .trim_end_matches(']')
                .trim()
                .to_owned()
        })
        .filter(|s| !s.is_empty())
        .collect();
    parts.join("  -  ")
}

fn lock_state(state: &Arc<Mutex<GuiState>>) -> MutexGuard<'_, GuiState> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Wires all Slint UI callbacks on `win` to `state`.
pub fn wire_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    wire_navigation_callbacks(win, state);
    wire_route_callbacks(win, state);
    wire_document_and_guide_callbacks(win, state);
    wire_quiz_callbacks(win, state);
    wire_intake_and_cook_callbacks(win, state);
    wire_profile_callbacks(win, state);
    wire_study_buddy_callbacks(win, state);
    wire_tutor_callbacks(win, state);
    wire_course_studio_callbacks(win, state);
    voice::wire_voice_callbacks(win, state);
}

fn wire_navigation_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_select_job(move |idx| {
            let mut guard = lock_state(&st);
            let filtered = guard.filtered_job_indices();
            if let Ok(pos) = usize::try_from(idx)
                && let Some(&real_idx) = filtered.get(pos)
            {
                guard.selected_job = real_idx;
                guard.quiz_index = 0;
                guard.combo = 0;
                guard.scored_questions.clear();
                guard.expanded_disclosures.clear();
                guard.tutor_session = None;
                guard.tutor_transcript.clear();
                guard.tutor_pending_preview = None;
                if let Some(w) = weak.upgrade() {
                    w.set_quiz_user_input(SharedString::default());
                    w.set_quiz_feedback(SharedString::default());
                    w.set_quiz_revealed(false);
                    w.set_question_answer_id(SharedString::default());
                    w.set_question_answer_text(SharedString::default());
                    guard.sync_to_window(&w);
                }
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_set_job_filter(move |query| {
            let mut guard = lock_state(&st);
            guard.job_filter = query.to_string();
            if let Some(w) = weak.upgrade() {
                guard.sync_jobs_sidebar(&w);
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_toggle_pin_selected_job(move || {
            let mut guard = lock_state(&st);
            let Some((job_id, was_pinned)) = guard
                .jobs
                .get(guard.selected_job)
                .map(|j| (j.job_id.clone(), j.is_pinned))
            else {
                return;
            };
            let msg = match toggle_job_pin(&guard.data_dir, &job_id, !was_pinned) {
                Ok(true) => {
                    guard.reload_workspace(Some(&job_id));
                    format!("Pinned '{job_id}' (protected from 180-day work pruning).")
                }
                Ok(false) => {
                    guard.reload_workspace(Some(&job_id));
                    format!("Unpinned '{job_id}'.")
                }
                Err(err) => format!("Pin update failed: {err}"),
            };
            if let Some(w) = weak.upgrade() {
                guard.sync_to_window(&w);
                w.set_status_message(SharedString::from(msg));
            }
        });
    }

    {
        let weak = win.as_weak();
        let st = Arc::clone(state);
        win.on_set_theme(move |mode| {
            let mut guard = lock_state(&st);
            guard.theme_mode = mode;
            let _ = save_ui_prefs_to_config(&guard.data_dir, Some(mode), None);
            if let Some(w) = weak.upgrade() {
                w.set_theme_mode(mode);
            }
        });
    }

    wire_palette_callbacks(win, state);
}

fn wire_palette_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let weak = win.as_weak();
        win.on_preview_palette(move |palette| {
            let normalized = i32::from(palette == 1);
            if let Some(w) = weak.upgrade() {
                w.set_palette_mode(normalized);
                let label = if normalized == 1 {
                    "Previewing Paper & Ink reading palette (unsaved)."
                } else {
                    "Previewing Studio default palette (unsaved)."
                };
                w.set_status_message(SharedString::from(label));
            }
        });
    }

    {
        let weak = win.as_weak();
        let st = Arc::clone(state);
        win.on_save_palette(move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let chosen = i32::from(w.get_palette_mode() == 1);
            let mut guard = lock_state(&st);
            guard.palette_mode = chosen;
            let msg = match save_ui_palette_to_config(&guard.data_dir, chosen) {
                Ok(()) => {
                    w.set_saved_palette_mode(chosen);
                    if chosen == 1 {
                        "Saved Paper & Ink reading palette."
                    } else {
                        "Saved Studio default palette."
                    }
                    .to_owned()
                }
                Err(err) => format!("Failed to save palette preference: {err}"),
            };
            w.set_status_message(SharedString::from(msg));
        });
    }

    {
        let weak = win.as_weak();
        let st = Arc::clone(state);
        win.on_cancel_palette_preview(move || {
            let saved = lock_state(&st).palette_mode;
            if let Some(w) = weak.upgrade() {
                w.set_palette_mode(saved);
                w.set_saved_palette_mode(saved);
                w.set_status_message(SharedString::from("Cancelled reading palette preview."));
            }
        });
    }

    {
        let weak = win.as_weak();
        let st = Arc::clone(state);
        win.on_reset_palette(move || {
            let mut guard = lock_state(&st);
            guard.palette_mode = 0;
            let msg = match save_ui_palette_to_config(&guard.data_dir, 0) {
                Ok(()) => "Reset reading palette to Studio default.".to_owned(),
                Err(err) => format!("Failed to reset palette preference: {err}"),
            };
            if let Some(w) = weak.upgrade() {
                w.set_palette_mode(0);
                w.set_saved_palette_mode(0);
                w.set_status_message(SharedString::from(msg));
            }
        });
    }
}

fn wire_route_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_refresh_routes(move || {
            let mut guard = lock_state(&st);
            guard.route_snapshot = probe_routes_snapshot(&guard.data_dir);
            if let Some(w) = weak.upgrade() {
                guard.sync_routes_to_window(&w);
                w.set_status_message(SharedString::from("Refreshed local route inventory."));
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_save_route_settings(move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let mut guard = lock_state(&st);
            let msg = match save_route_settings_to_config(
                &guard.data_dir,
                w.get_config_local_url().as_str(),
                w.get_config_run_cap_usd().as_str(),
                w.get_config_week_cap_usd().as_str(),
            ) {
                Ok(ok) => {
                    guard.route_snapshot = probe_routes_snapshot(&guard.data_dir);
                    ok
                }
                Err(err) => err,
            };
            guard.sync_routes_to_window(&w);
            w.set_status_message(SharedString::from(msg));
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_toggle_route(move |route_id| {
            let mut guard = lock_state(&st);
            let id = route_id.to_string();
            let already_enabled = guard
                .route_snapshot
                .routes
                .iter()
                .any(|r| r.id == id && r.enabled);
            if already_enabled {
                let msg = match set_route_opt_in(&guard.data_dir, &id, false) {
                    Ok(ok) => {
                        guard.route_snapshot = probe_routes_snapshot(&guard.data_dir);
                        ok
                    }
                    Err(err) => err,
                };
                guard.pending_policy_route = None;
                if let Some(w) = weak.upgrade() {
                    guard.sync_routes_to_window(&w);
                    w.set_status_message(SharedString::from(msg));
                }
            } else {
                guard.pending_policy_route = Some(id);
                if let Some(w) = weak.upgrade() {
                    guard.sync_routes_to_window(&w);
                }
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_confirm_enable_route(move || {
            let mut guard = lock_state(&st);
            let Some(route_id) = guard.pending_policy_route.take() else {
                return;
            };
            let msg = match set_route_opt_in(&guard.data_dir, &route_id, true) {
                Ok(ok) => {
                    guard.route_snapshot = probe_routes_snapshot(&guard.data_dir);
                    ok
                }
                Err(err) => err,
            };
            if let Some(w) = weak.upgrade() {
                guard.sync_routes_to_window(&w);
                w.set_status_message(SharedString::from(msg));
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_cancel_enable_route(move || {
            let mut guard = lock_state(&st);
            guard.pending_policy_route = None;
            if let Some(w) = weak.upgrade() {
                guard.sync_routes_to_window(&w);
            }
        });
    }
}

fn wire_document_and_guide_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_copy_deliverable(move || {
            let guard = lock_state(&st);
            let msg = if let Some(job) = guard.jobs.get(guard.selected_job) {
                match copy_text_to_clipboard(&job.deliverable) {
                    Ok(()) => format!("Copied '{}' Markdown to clipboard.", job.title),
                    Err(err) => err,
                }
            } else {
                "No assignment selected to copy.".into()
            };
            if let Some(w) = weak.upgrade() {
                w.set_status_message(SharedString::from(msg));
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        let busy = Arc::new(AtomicBool::new(false));
        win.on_export_deliverable_docx(move || {
            let say = |text: &str| {
                if let Some(w) = weak.upgrade() {
                    w.set_status_message(SharedString::from(text));
                }
            };
            let job = {
                let guard = lock_state(&st);
                guard.jobs.get(guard.selected_job).cloned()
            };
            let Some(job) = job else {
                say("No assignment selected to export.");
                return;
            };
            if busy.swap(true, Ordering::AcqRel) {
                say("An export is already running.");
                return;
            }
            say("Exporting...");
            // A large worksheet can take a while, so the window must not wait for it.
            let weak_bg = weak.clone();
            let busy = Arc::clone(&busy);
            std::thread::spawn(move || {
                struct ResetFlag(Arc<AtomicBool>);
                impl Drop for ResetFlag {
                    fn drop(&mut self) {
                        self.0.store(false, Ordering::Release);
                    }
                }
                let reset = ResetFlag(busy);
                let msg = export_message(&job);
                drop(reset);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = weak_bg.upgrade() {
                        w.set_status_message(SharedString::from(msg));
                    }
                });
            });
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_open_output_folder(move || {
            let guard = lock_state(&st);
            let msg = if let Some(job) = guard.jobs.get(guard.selected_job) {
                match open_folder_in_os(&job.output_dir) {
                    Ok(()) => format!("Opened output/{}/.", job.job_id),
                    Err(err) => err,
                }
            } else {
                "No assignment selected.".into()
            };
            if let Some(w) = weak.upgrade() {
                w.set_status_message(SharedString::from(msg));
            }
        });
    }

    wire_guide_and_question_callbacks(win, state);
    wire_read_aloud_callback(win, state);
    wire_retune_callback(win, state);
}

fn wire_guide_and_question_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_set_guide_slice(move |slice| {
            let mut guard = lock_state(&st);
            guard.guide_slice = usize::try_from(slice).unwrap_or(1);
            guard.expanded_disclosures.clear();
            if let Some(w) = weak.upgrade() {
                guard.sync_active_job(&w);
                guard.sync_study_buddy_to_window(&w);
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_toggle_guide_disclosure(move |disclosure_id| {
            let mut guard = lock_state(&st);
            if !guard.expanded_disclosures.remove(&disclosure_id) {
                guard.expanded_disclosures.insert(disclosure_id);
            }
            if let Some(w) = weak.upgrade() {
                guard.sync_active_job(&w);
                guard.sync_study_buddy_to_window(&w);
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_submit_question_answer(move |qid, answer| {
            let mut guard = lock_state(&st);
            let Some(job_id) = guard.jobs.get(guard.selected_job).map(|j| j.job_id.clone()) else {
                return;
            };
            let msg = match save_question_answer(&guard.data_dir, &job_id, &qid, &answer) {
                Ok(()) => {
                    guard.reload_workspace(Some(&job_id));
                    format!("Saved answer for {qid}.")
                }
                Err(err) => err,
            };
            if let Some(w) = weak.upgrade() {
                w.set_question_answer_text(SharedString::default());
                w.set_status_message(SharedString::from(msg));
                guard.sync_to_window(&w);
            }
        });
    }
}

fn wire_read_aloud_callback(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    let st = Arc::clone(state);
    let weak = win.as_weak();
    win.on_trigger_read_aloud(move || {
        let guard = lock_state(&st);
        let Some(job) = guard.jobs.get(guard.selected_job) else {
            if let Some(w) = weak.upgrade() {
                w.set_status_message(SharedString::from("Select an assignment to read aloud."));
            }
            return;
        };
        let tts_busy = Arc::clone(&guard.tts_busy);
        if tts_busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            if let Some(w) = weak.upgrade() {
                w.set_status_message(SharedString::from("Local read-aloud is already speaking."));
            }
            return;
        }
        let slice = match guard.guide_slice {
            0 => ReadSlice::TwoMinutes,
            1 => ReadSlice::FifteenMinutes,
            _ => ReadSlice::FullGuide,
        };
        let segs = build_read_aloud_script(&job.study_guide, slice);
        let backend = detect_local_tts();
        let count = segs.len();
        if let Some(w) = weak.upgrade() {
            w.set_status_message(SharedString::from(format!(
                "Reading {count} segment(s) locally via {}...",
                backend.as_str()
            )));
        }
        let weak_bg = weak.clone();
        std::thread::spawn(move || {
            struct ResetFlag(Arc<AtomicBool>);
            impl Drop for ResetFlag {
                fn drop(&mut self) {
                    self.0.store(false, Ordering::Release);
                }
            }
            let _reset = ResetFlag(tts_busy);
            let msg = match speak_local(&segs, backend) {
                Ok(()) => format!("Spoke {count} segment(s) via {}.", backend.as_str()),
                Err(err) => format!("Read-aloud: {err}"),
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(w) = weak_bg.upgrade() {
                    w.set_status_message(SharedString::from(msg));
                }
            });
        });
    });
}

#[allow(clippy::too_many_lines)]
fn wire_retune_callback(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_steer_active_job(move |note| {
            let trimmed = note.trim();
            if trimmed.is_empty() {
                if let Some(w) = weak.upgrade() {
                    w.set_status_message(SharedString::from(
                        "Enter a short steering instruction first.",
                    ));
                }
                return;
            }
            let (job_id_opt, data_dir) = {
                let guard = lock_state(&st);
                let job_id = guard.jobs.get(guard.selected_job).map(|j| j.job_id.clone());
                (job_id, guard.data_dir.clone())
            };
            let msg = if let Some(job_id) = job_id_opt {
                match data_dir.job(&job_id) {
                    Ok(layout) => {
                        match homeworky::harness::append_steering_note(&layout, trimmed) {
                            Ok(()) => {
                                if let Some(w) = weak.upgrade() {
                                    w.set_steer_input(SharedString::new());
                                }
                                format!("Queued mid-flight steering for '{job_id}'.")
                            }
                            Err(err) => format!("Could not queue steering note: {err}"),
                        }
                    }
                    Err(err) => format!("Invalid job id '{job_id}': {err}"),
                }
            } else {
                "Select an active assignment to steer.".into()
            };
            if let Some(w) = weak.upgrade() {
                w.set_status_message(SharedString::from(msg));
            }
        });
    }

    {
        let weak = win.as_weak();
        win.on_fix_claim_row(move |row_text| {
            let clean = row_text.trim();
            if clean.is_empty() {
                return;
            }
            let excerpt = homeworky::passages::bounded_unicode_excerpt(clean, 140);
            let prefill = format!(
                "Verify and revise this claim strictly against the cited workspace source(s) (remove any unsupported figures): {excerpt}"
            );
            if let Some(w) = weak.upgrade() {
                w.set_retune_input(SharedString::from(prefill));
                w.set_status_message(SharedString::from(
                    "Prepared surgical retune note from Claim Check Sheet; click Retune to apply.",
                ));
            }
        });
    }

    let st = Arc::clone(state);
    let weak = win.as_weak();
    win.on_submit_retune(move |feedback| {
        let fb = feedback.trim().to_owned();
        if fb.is_empty() {
            if let Some(w) = weak.upgrade() {
                w.set_status_message(SharedString::from("Enter a short retune note first."));
            }
            return;
        }
        let (job_id, busy, data_dir, tone) = {
            let guard = lock_state(&st);
            let Some(job_id) = guard.jobs.get(guard.selected_job).map(|j| j.job_id.clone()) else {
                return;
            };
            (
                job_id,
                Arc::clone(&guard.cooking_busy),
                guard.data_dir.clone(),
                guard.tone,
            )
        };
        if busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            if let Some(w) = weak.upgrade() {
                w.set_status_message(SharedString::from("A drafting run is already active."));
            }
            return;
        }
        let (route_id, model_id) = weak.upgrade().map_or_else(
            || ("local-openai".into(), "local-model".into()),
            |w| {
                (
                    w.get_draft_route_id().to_string(),
                    w.get_draft_model_id().to_string(),
                )
            },
        );
        if let Some(w) = weak.upgrade() {
            w.set_is_cooking(true);
            w.set_cooking_stage(7);
            w.set_cooking_label(SharedString::from("Retuning"));
            w.set_cooking_detail(SharedString::from(format!("Applying '{fb}'...")));
            w.set_retune_input(SharedString::default());
        }

        let st_bg = Arc::clone(&st);
        let weak_bg = weak.clone();
        std::thread::spawn(move || {
            let outcome = run_retune_job(&data_dir, &job_id, &fb, &route_id, &model_id, tone);
            busy.store(false, Ordering::Release);
            let _ = slint::invoke_from_event_loop(move || {
                let mut g = lock_state(&st_bg);
                g.reload_workspace(Some(&job_id));
                if let Some(w) = weak_bg.upgrade() {
                    w.set_is_cooking(false);
                    w.set_status_message(SharedString::from(match outcome {
                        Ok(msg) => msg,
                        Err(err) => format!("Retune failed: {err}"),
                    }));
                    g.sync_to_window(&w);
                }
            });
        });
    });
}

/// Exports a job and says where the file is, and where to read what is not on the sheet.
fn export_message(job: &GuiJob) -> String {
    match export_job_docx(job) {
        Ok(dst) => {
            let name = dst
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("deliverable.docx");
            let incomplete =
                name.ends_with("-with-answer-pages.pdf") || name.ends_with("-partly-filled.pdf");
            let more = if incomplete {
                " Some answers are not in their boxes. The notes next to it say which."
            } else {
                ""
            };
            format!("Exported output/{}/{name}.{more}", job.job_id)
        }
        Err(err) => format!("Export failed: {err}"),
    }
}

fn run_retune_job(
    data_dir: &DataDir,
    job_id: &str,
    feedback: &str,
    route_id: &str,
    model_id: &str,
    tone: FunTone,
) -> Result<String, String> {
    let layout = data_dir.job(job_id).map_err(|e| e.to_string())?;
    let config = Config::load_or_default(data_dir).map_err(|e| e.to_string())?;
    let model = if model_id.trim().is_empty() {
        "local-model"
    } else {
        model_id.trim()
    };
    let adapter = resolve_full_route_adapter_for_job(
        route_id,
        data_dir,
        job_id,
        &config,
        None,
        model,
        None,
        Duration::from_secs(300),
    )
    .ok();
    let writer = adapter.as_deref().map(|a| (a, model));
    let res = run_retune(
        &layout,
        feedback,
        writer,
        writer,
        &VoiceOptions {
            retonr_binary: None,
            export_docx: false,
            fun_tone: tone,
        },
    )
    .map_err(|e| e.to_string())?;
    if let Ok(bind) = ProfileBind::read_from_job(&layout) {
        let _ = ProfileStore::new(data_dir).record_learning_pattern(
            &bind.profile_id,
            &format!("Preference from retune: {}", feedback.trim()),
        );
    }
    Ok(format!(
        "Retune complete ({}): rerun {}.",
        res.scope.as_str(),
        res.rerun_stages.join(", ")
    ))
}

fn wire_quiz_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_set_tone(move |tone_idx| {
            let mut guard = lock_state(&st);
            guard.tone = match tone_idx {
                0 => FunTone::Plain,
                2 => FunTone::Hype,
                3 => FunTone::Unhinged,
                _ => FunTone::Chill,
            };
            let _ = save_ui_prefs_to_config(&guard.data_dir, None, Some(tone_idx));
            if let Some(w) = weak.upgrade() {
                guard.sync_active_job(&w);
                guard.sync_study_buddy_to_window(&w);
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_check_quiz_answer(move |input| {
            let mut guard = lock_state(&st);
            let tone = guard.tone;
            let idx = guard.quiz_index;
            let sel = guard.selected_job;
            let graded = guard.jobs.get(sel).and_then(|job| {
                let level = job.level.clone();
                job.quiz
                    .as_ref()
                    .and_then(|bank| bank.questions.get(idx))
                    .map(|q| (grade_response(q, input.as_str()), q.is_boss, level))
            });
            let feedback = if let Some((grade, is_boss, level)) = graded {
                match grade {
                    AnswerGrade::Correct => {
                        if guard.scored_questions.insert((sel, idx)) {
                            guard.combo += 1;
                        }
                        quiz_feedback_line(tone, &level, true, guard.combo, is_boss)
                    }
                    AnswerGrade::Partial => format!(
                        "Partial match - {}",
                        quiz_feedback_line(tone, &level, false, 0, is_boss)
                    ),
                    AnswerGrade::Incorrect => {
                        guard.combo = 0;
                        guard.scored_questions.insert((sel, idx));
                        quiz_feedback_line(tone, &level, false, 0, is_boss)
                    }
                    AnswerGrade::NeedsReview => {
                        guard.combo = 0;
                        "Needs review - compare your response against the model answer below."
                            .into()
                    }
                    AnswerGrade::Skipped => {
                        guard.combo = 0;
                        "Skipped - no penalty. Compare against the model answer below.".into()
                    }
                }
            } else {
                "No active quiz question.".into()
            };
            if let Some(w) = weak.upgrade() {
                w.set_quiz_feedback(SharedString::from(feedback));
                w.set_quiz_revealed(true);
            }
        });
    }

    {
        let weak = win.as_weak();
        win.on_reveal_quiz_answer(move || {
            if let Some(w) = weak.upgrade() {
                w.set_quiz_feedback(SharedString::from("Model answer:"));
                w.set_quiz_revealed(true);
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_next_quiz_question(move || {
            let mut guard = lock_state(&st);
            if let Some(job) = guard.jobs.get(guard.selected_job)
                && let Some(bank) = &job.quiz
                && !bank.questions.is_empty()
            {
                guard.quiz_index = (guard.quiz_index + 1) % bank.questions.len();
            }
            if let Some(w) = weak.upgrade() {
                w.set_quiz_user_input(SharedString::default());
                w.set_quiz_feedback(SharedString::default());
                w.set_quiz_revealed(false);
                guard.sync_active_job(&w);
            }
        });
    }
}

fn wire_intake_and_cook_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    wire_staged_file_callbacks(win, state);
    wire_draft_context_callbacks(win, state);
    wire_run_and_resume_callbacks(win, state);
}

fn wire_draft_context_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_select_draft_profile(move |_| {
            let guard = lock_state(&st);
            if let Some(w) = weak.upgrade() {
                guard.sync_draft_route_context_preview(&w);
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_update_draft_level_override(move |_| {
            let guard = lock_state(&st);
            if let Some(w) = weak.upgrade() {
                guard.sync_draft_route_context_preview(&w);
            }
        });
    }

    {
        let weak = win.as_weak();
        win.on_update_draft_vision_model(move |val| {
            if let Some(w) = weak.upgrade() {
                let trimmed = val.trim().to_owned();
                w.set_draft_vision_model(SharedString::from(&trimmed));
                if !trimmed.is_empty() {
                    w.set_status_message(SharedString::from(format!(
                        "Optional local vision model set to '{trimmed}'."
                    )));
                }
            }
        });
    }
}

fn stage_paths_into_window(state: &Arc<Mutex<GuiState>>, win: &MainWindow, paths: &[PathBuf]) {
    if paths.is_empty() {
        return;
    }
    let mut guard = lock_state(state);
    let msg = guard.handle_dropped_paths(paths);
    if win.get_draft_job_id().as_str() == "assignment-01"
        || win.get_draft_job_id().trim().is_empty()
    {
        let suggested = suggest_job_id(&guard.staged_files, win.get_draft_prompt().as_str());
        win.set_draft_job_id(SharedString::from(suggested));
    }
    guard.sync_staged_files(win);
    win.set_status_message(SharedString::from(msg));
}

fn wire_staged_file_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_browse_files(move || {
            let paths = pick_homework_files_native();
            if let Some(w) = weak.upgrade() {
                stage_paths_into_window(&st, &w, &paths);
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_add_file_path(move |raw_path| {
            let trimmed = raw_path.trim().trim_matches('"');
            if trimmed.is_empty() {
                return;
            }
            if let Some(w) = weak.upgrade() {
                w.set_attach_path_input(SharedString::default());
                stage_paths_into_window(&st, &w, &[PathBuf::from(trimmed)]);
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_remove_staged_file(move |idx| {
            let mut guard = lock_state(&st);
            if let Ok(i) = usize::try_from(idx)
                && i < guard.staged_files.len()
            {
                guard.staged_files.remove(i);
            }
            if let Some(w) = weak.upgrade() {
                guard.sync_staged_files(&w);
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_toggle_local_ocr(move || {
            let mut guard = lock_state(&st);
            if guard.tesseract_available {
                guard.use_local_ocr = !guard.use_local_ocr;
            }
            if let Some(w) = weak.upgrade() {
                w.set_use_local_ocr(guard.use_local_ocr);
                w.set_status_message(SharedString::from(if guard.use_local_ocr {
                    "Local offline Tesseract OCR enabled for scanned PDFs and photos."
                } else {
                    "Local offline OCR turned off."
                }));
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_toggle_staged_file_role(move |idx| {
            let mut guard = lock_state(&st);
            if let Ok(i) = usize::try_from(idx)
                && let Some(file) = guard.staged_files.get_mut(i)
                && file.is_text
            {
                file.role = file.role.next();
            }
            if let Some(w) = weak.upgrade() {
                guard.sync_staged_files(&w);
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_clear_staged_files(move || {
            let mut guard = lock_state(&st);
            guard.staged_files.clear();
            if let Some(w) = weak.upgrade() {
                guard.sync_staged_files(&w);
                w.set_status_message(SharedString::from("Cleared attached files."));
            }
        });
    }
}

fn wire_run_and_resume_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_start_drafting(move |run_full| {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let intake_out = {
                let mut guard = lock_state(&st);
                run_intake_from_window(&mut guard, &w)
            };
            match intake_out {
                Ok((job_id, tasks, gaps, readings, warning)) => {
                    {
                        let mut guard = lock_state(&st);
                        guard.staged_files.clear();
                        guard.voice.draft_started();
                        guard.reload_workspace(Some(&job_id));
                        guard.sync_to_window(&w);
                    }
                    w.set_draft_prompt(SharedString::default());
                    w.set_draft_level_override(SharedString::default());
                    w.set_draft_vision_model(SharedString::default());
                    w.set_workspace_mode(0);
                    w.set_job_tab(0);
                    let reading_note = if readings > 0 {
                        format!(", {readings} reading(s) indexed")
                    } else {
                        String::new()
                    };
                    let warn_note = warning
                        .as_deref()
                        .map_or_default(|m| format!("  {m}"));
                    w.set_status_message(SharedString::from(format!(
                        "Intake saved for '{job_id}' ({tasks} task(s), {gaps} open question(s){reading_note}).{warn_note}"
                    )));
                    if run_full {
                        let req = PipelineBgRequest {
                            job_id,
                            route_id: w.get_draft_route_id().to_string(),
                            model_id: w.get_draft_model_id().to_string(),
                            versions: usize::try_from(w.get_draft_versions())
                                .unwrap_or(1)
                                .clamp(1, 2),
                            max_loops: u64::try_from(w.get_draft_max_loops())
                                .unwrap_or(1)
                                .clamp(1, 2),
                            execution_mode: gui_execution_mode(w.get_draft_execution_mode()),
                            resume: false,
                        };
                        spawn_pipeline_cooking(&w, &st, req);
                    }
                }
                Err(err) => {
                    w.set_status_message(SharedString::from(err));
                }
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_resume_selected_job(move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let job_id = {
                let guard = lock_state(&st);
                guard.jobs.get(guard.selected_job).map(|j| j.job_id.clone())
            };
            if let Some(id) = job_id {
                let req = PipelineBgRequest {
                    job_id: id,
                    route_id: w.get_draft_route_id().to_string(),
                    model_id: w.get_draft_model_id().to_string(),
                    versions: usize::try_from(w.get_draft_versions())
                        .unwrap_or(1)
                        .clamp(1, 2),
                    max_loops: u64::try_from(w.get_draft_max_loops())
                        .unwrap_or(1)
                        .clamp(1, 2),
                    execution_mode: gui_execution_mode(w.get_draft_execution_mode()),
                    resume: true,
                };
                spawn_pipeline_cooking(&w, &st, req);
            }
        });
    }
}

fn run_intake_from_window(
    guard: &mut GuiState,
    win: &MainWindow,
) -> Result<(String, usize, usize, usize, Option<String>), String> {
    let prompt = win.get_draft_prompt().to_string();
    let vision_model = win.get_draft_vision_model().to_string();
    let (sources, vision_warning) = build_intake_sources_with_vision(
        &guard.data_dir,
        &guard.staged_files,
        &prompt,
        guard.use_local_ocr,
        Some(&vision_model),
    );
    if sources.is_empty() {
        return Err("Drop an assignment file or paste a prompt before starting.".into());
    }
    let raw_job_id = win.get_draft_job_id().trim().to_owned();
    let job_id = if raw_job_id.is_empty() {
        suggest_job_id(&guard.staged_files, &prompt)
    } else {
        raw_job_id
    };
    let profile_id = win.get_draft_profile_id().trim().to_owned();
    let store = ProfileStore::new(&guard.data_dir);
    let profile = store.load(&profile_id).map_err(|err| {
        format!("Profile '{profile_id}' not found ({err}). Create or select a profile first.")
    })?;
    let level_override_raw = win.get_draft_level_override().to_string();
    let level_override = match EducationLevel::parse(&level_override_raw) {
        Ok(lvl) if !lvl.is_unspecified() => Some(lvl),
        Ok(_) => None,
        Err(err) => return Err(format!("Invalid per-job level override: {err}")),
    };
    let res = run_intake(
        &guard.data_dir,
        &profile,
        &IntakeRequest {
            job_id: job_id.clone(),
            sources,
            explicit_date: None,
            level_override,
            today: CivilDate::today_utc(),
        },
    )
    .map_err(|err| format!("Intake error: {err}"))?;
    let mut readings =
        ingest_staged_readings(&res.layout, &guard.staged_files, guard.use_local_ocr);
    let course_id = win.get_draft_course_id().trim().to_owned();
    if !course_id.is_empty() {
        let att = attach_course_to_job(&guard.data_dir, &course_id, &res.layout)
            .map_err(|err| format!("Failed to attach class '{course_id}': {err}"))?;
        readings += att.citable_sources_added;
    }
    Ok((
        res.layout.job_id().to_owned(),
        res.requirements.tasks.len(),
        res.requirements.open_gaps.len(),
        readings,
        vision_warning,
    ))
}

struct PipelineBgRequest {
    job_id: String,
    route_id: String,
    model_id: String,
    versions: usize,
    max_loops: u64,
    execution_mode: ExecutionMode,
    resume: bool,
}

const fn gui_execution_mode(idx: i32) -> ExecutionMode {
    match idx {
        1 => ExecutionMode::Agent,
        2 => ExecutionMode::Classic,
        _ => ExecutionMode::Auto,
    }
}

fn spawn_pipeline_cooking(win: &MainWindow, state: &Arc<Mutex<GuiState>>, req: PipelineBgRequest) {
    let (data_dir, tone, busy) = {
        let guard = lock_state(state);
        (
            guard.data_dir.clone(),
            guard.tone,
            Arc::clone(&guard.cooking_busy),
        )
    };
    if busy
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        win.set_status_message(SharedString::from("A drafting run is already in progress."));
        return;
    }

    win.set_is_cooking(true);
    win.set_cooking_stage(1);
    win.set_cooking_label(SharedString::from("Stage 1/9"));
    win.set_cooking_detail(SharedString::from(format!(
        "Preparing '{}' on {}...",
        req.job_id, req.route_id
    )));

    let weak_bg = win.as_weak();
    let st_bg = Arc::clone(state);
    std::thread::spawn(move || {
        struct ResetFlag(Arc<AtomicBool>);
        impl Drop for ResetFlag {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        let _reset = ResetFlag(busy);
        let job_id = req.job_id.clone();
        let outcome = execute_pipeline_background(&data_dir, &req, tone, &weak_bg);
        let _ = slint::invoke_from_event_loop(move || {
            let mut guard = lock_state(&st_bg);
            guard.reload_workspace(Some(&job_id));
            if let Some(w) = weak_bg.upgrade() {
                w.set_is_cooking(false);
                w.set_status_message(SharedString::from(match outcome {
                    Ok(msg) => msg,
                    Err(err) => err,
                }));
                guard.sync_to_window(&w);
            }
        });
    });
}

fn execute_pipeline_background(
    data_dir: &DataDir,
    req: &PipelineBgRequest,
    tone: FunTone,
    weak: &slint::Weak<MainWindow>,
) -> Result<String, String> {
    let layout = data_dir.job(&req.job_id).map_err(|e| e.to_string())?;
    let config = Config::load_or_default(data_dir).map_err(|e| e.to_string())?;
    let model = if req.model_id.trim().is_empty() {
        "local-model".to_owned()
    } else {
        req.model_id.trim().to_owned()
    };
    let adapter = resolve_full_route_adapter_for_job(
        &req.route_id,
        data_dir,
        &req.job_id,
        &config,
        None,
        &model,
        None,
        Duration::from_secs(300),
    )?;
    let opts = PipelineRunOptions {
        writer: (adapter.as_ref(), model.clone()),
        judge: (adapter.as_ref(), model.clone()),
        versions: req.versions,
        max_loops: req.max_loops,
        voice: VoiceOptions {
            retonr_binary: None,
            export_docx: false,
            fun_tone: tone,
        },
        resume: req.resume,
    };
    let policy_cfg = PipelinePolicyConfig {
        mode: req.execution_mode,
        ..PipelinePolicyConfig::default()
    };
    let res =
        run_pipeline_with_policy_and_progress(data_dir, &layout, &opts, &policy_cfg, |progress| {
            let w_step = weak.clone();
            let stage = i32::try_from(progress.stage_number).unwrap_or(2);
            let label = format!(
                "Stage {}/9 - {}",
                progress.stage_number, progress.stage_name
            );
            let detail = progress.detail;
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(w) = w_step.upgrade() {
                    w.set_cooking_stage(stage);
                    w.set_cooking_label(SharedString::from(label));
                    w.set_cooking_detail(SharedString::from(detail));
                }
            });
        })
        .map_err(|err| format!("Drafting halted: {err}"))?;

    // Post-delivery optional enrichment: deliverable is ALREADY written on disk and never delayed.
    if let (Ok(reqs), Ok(bind), Ok(guide)) = (
        Requirements::read_from_file(&layout.requirements_path()),
        ProfileBind::read_from_job(&layout),
        fs::read_to_string(layout.study_guide_path()),
    ) {
        let enriched = enrich_study_guide_if_valid(&guide, &bind, &reqs, adapter.as_ref(), &model);
        if enriched != guide {
            let _ = write_atomic(&layout.study_guide_path(), enriched.as_bytes());
        }
    }

    Ok(format!(
        "Draft ready in output/{}/ ({} words, {} unresolved citation(s)).",
        req.job_id,
        res.qa_report.word_count,
        res.qa_report.unresolved_citations.len()
    ))
}

fn wire_profile_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    wire_profile_edit_callbacks(win, state);
    wire_profile_advance_callbacks(win, state);
}

fn wire_profile_edit_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_select_profile(move |idx| {
            let mut guard = lock_state(&st);
            if let Ok(i) = usize::try_from(idx)
                && i < guard.profiles.len()
            {
                guard.selected_profile = i;
                guard.pending_advance = None;
                if let Some(w) = weak.upgrade() {
                    guard.sync_profiles_to_window(&w);
                }
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_new_profile(move || {
            let mut guard = lock_state(&st);
            guard.pending_advance = None;
            if let Some(w) = weak.upgrade() {
                w.set_prof_id(SharedString::from("student"));
                w.set_prof_name(SharedString::default());
                w.set_prof_level(SharedString::default());
                w.set_prof_course(SharedString::default());
                w.set_prof_language(SharedString::default());
                w.set_prof_location(SharedString::default());
                w.set_prof_locale(SharedString::default());
                w.set_prof_culture(SharedString::default());
                w.set_prof_style_guide(SharedString::default());
                w.set_prof_writing_prefs(SharedString::default());
                w.set_prof_about_me(SharedString::default());
                w.set_prof_note_input(SharedString::default());
                w.set_prof_personal_notes(ModelRc::new(VecModel::from(Vec::<SharedString>::new())));
                w.set_prof_learning_patterns(ModelRc::new(VecModel::from(
                    Vec::<SharedString>::new(),
                )));
                w.set_prof_validation_error(SharedString::default());
                w.set_prof_advance_pending(false);
                w.set_status_message(SharedString::from("Editing new profile."));
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_save_profile(move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let mut guard = lock_state(&st);
            match save_profile_from_window(&mut guard, &w) {
                Ok(msg) => {
                    w.set_prof_validation_error(SharedString::default());
                    w.set_status_message(SharedString::from(msg));
                    guard.sync_profiles_to_window(&w);
                }
                Err(err) => {
                    // Explain the error clearly WITHOUT discarding unsaved edits in the form!
                    w.set_prof_validation_error(SharedString::from(&err));
                    w.set_status_message(SharedString::from(err));
                }
            }
        });
    }
}

fn wire_profile_advance_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_request_advance_level(move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let mut guard = lock_state(&st);
            let id = w.get_prof_id().trim().to_owned();
            let store = ProfileStore::new(&guard.data_dir);
            match store.advance(&id, false) {
                Ok(prop) => {
                    if let Some(next) = prop.proposed {
                        guard.pending_advance = Some((id, next));
                    } else {
                        w.set_status_message(SharedString::from(
                            "No automatic next level for this profile.",
                        ));
                    }
                }
                Err(err) => {
                    w.set_status_message(SharedString::from(format!(
                        "Save profile before advancing ({err})."
                    )));
                }
            }
            guard.sync_profiles_to_window(&w);
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_confirm_advance_level(move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let mut guard = lock_state(&st);
            if let Some((id, _)) = guard.pending_advance.take() {
                let store = ProfileStore::new(&guard.data_dir);
                let msg = match store.advance(&id, true) {
                    Ok(prop) if prop.applied => {
                        guard.profiles = load_profiles(&guard.data_dir);
                        if let Some(pos) = guard.profiles.iter().position(|p| p.id == id) {
                            guard.selected_profile = pos;
                        }
                        format!(
                            "Advanced '{id}' to {}.",
                            prop.proposed
                                .map_or_else(|| prop.current.as_canonical(), |n| n.as_canonical())
                        )
                    }
                    Ok(_) => "Level was not changed.".into(),
                    Err(err) => format!("Could not advance level: {err}"),
                };
                w.set_status_message(SharedString::from(msg));
            }
            guard.sync_profiles_to_window(&w);
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_cancel_advance_level(move || {
            let mut guard = lock_state(&st);
            guard.pending_advance = None;
            if let Some(w) = weak.upgrade() {
                guard.sync_profiles_to_window(&w);
            }
        });
    }
    wire_profile_notes_and_growth_callbacks(win, state);
}

fn wire_profile_notes_and_growth_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_add_profile_note(move |raw| {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let note = raw.trim().to_owned();
            if note.is_empty() {
                return;
            }
            let id = w.get_prof_id().trim().to_owned();
            let mut guard = lock_state(&st);
            let store = ProfileStore::new(&guard.data_dir);
            let msg = match store.add_personal_note(&id, &note) {
                Ok(p) => {
                    guard.profiles = load_profiles(&guard.data_dir);
                    if let Some(pos) = guard.profiles.iter().position(|pr| pr.id == p.id) {
                        guard.selected_profile = pos;
                    }
                    w.set_prof_note_input(SharedString::default());
                    format!("Added personal note to profile '{}'.", p.id)
                }
                Err(err) => format!("Save profile '{id}' first before adding notes ({err})."),
            };
            guard.sync_profiles_to_window(&w);
            w.set_status_message(SharedString::from(msg));
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_clear_profile_patterns(move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let id = w.get_prof_id().trim().to_owned();
            let mut guard = lock_state(&st);
            let store = ProfileStore::new(&guard.data_dir);
            let msg = match store.clear_learning_patterns(&id) {
                Ok(_) => {
                    guard.profiles = load_profiles(&guard.data_dir);
                    format!("Cleared remembered growth patterns for '{id}'.")
                }
                Err(err) => format!("Could not clear patterns: {err}"),
            };
            guard.sync_profiles_to_window(&w);
            w.set_status_message(SharedString::from(msg));
        });
    }
}

#[allow(clippy::too_many_lines)]
fn wire_study_buddy_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_set_study_buddy(move |idx| {
            let mut guard = lock_state(&st);
            let buddy = StudyBuddy::from_index(idx);
            guard.study_buddy = buddy;
            guard.buddy_controller.set_buddy(buddy);
            guard.buddy_clicks = 0;
            if buddy != StudyBuddy::Off {
                guard.buddy_controller.trigger_wave();
            }
            let status = match save_study_buddy_to_config(&guard.data_dir, buddy) {
                Ok(()) if buddy == StudyBuddy::Off => "Study Buddy hidden.".into(),
                Ok(()) => format!(
                    "Study Buddy set to {} ({}).",
                    buddy.display_name(),
                    buddy.role_tagline()
                ),
                Err(err) => format!("Could not save Study Buddy: {err}"),
            };
            if let Some(w) = weak.upgrade() {
                guard.sync_study_buddy_to_window(&w);
                guard.sync_tutor_to_window(&w);
                w.set_status_message(SharedString::from(status));
            }
        });
    }

    {
        let weak = win.as_weak();
        win.on_preview_buddy_pose(move |pidx| {
            let clamped = pidx.clamp(0, 5);
            let pose = BuddyPose::from_preview_index(clamped);
            if let Some(w) = weak.upgrade() {
                w.set_buddy_preview_pose_idx(clamped);
                UI_BUDDY_SPRITES.with(|cache| {
                    if let (Some(p), Some(b), Some(n), Some(k)) = (
                        cache.image_for(StudyBuddy::Pip, pose),
                        cache.image_for(StudyBuddy::Byte, pose),
                        cache.image_for(StudyBuddy::Nibble, pose),
                        cache.image_for(StudyBuddy::Kitsune, pose),
                    ) {
                        w.set_buddy_preview_pip(p);
                        w.set_buddy_preview_byte(b);
                        w.set_buddy_preview_nibble(n);
                        w.set_buddy_preview_kitsune(k);
                        w.set_buddy_has_previews(true);
                    }
                });
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_set_buddy_reduced_motion(move |reduced| {
            let mut guard = lock_state(&st);
            guard.buddy_controller.set_reduced_motion(reduced);
            let status = match save_buddy_reduced_motion_to_config(&guard.data_dir, reduced) {
                Ok(()) if reduced => "Study Buddy reduced motion enabled (static poses).".into(),
                Ok(()) => "Study Buddy animations enabled.".into(),
                Err(err) => format!("Could not save reduced motion setting: {err}"),
            };
            if let Some(w) = weak.upgrade() {
                guard.sync_study_buddy_to_window(&w);
                w.set_status_message(SharedString::from(status));
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_tick_study_buddy(move || {
            let mut guard = lock_state(&st);
            if !guard.buddy_controller.should_run_timer() {
                return;
            }
            guard.buddy_controller.advance_tick();
            if let Some(w) = weak.upgrade() {
                guard.sync_study_buddy_to_window(&w);
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_poke_study_buddy(move || {
            let mut guard = lock_state(&st);
            guard.buddy_clicks = guard.buddy_clicks.saturating_add(1);
            guard.buddy_controller.trigger_wave();
            if let Some(w) = weak.upgrade() {
                guard.sync_study_buddy_to_window(&w);
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_dismiss_study_buddy(move || {
            let mut guard = lock_state(&st);
            guard.study_buddy = StudyBuddy::Off;
            guard.buddy_controller.set_buddy(StudyBuddy::Off);
            let _ = save_study_buddy_to_config(&guard.data_dir, StudyBuddy::Off);
            if let Some(w) = weak.upgrade() {
                guard.sync_study_buddy_to_window(&w);
                guard.sync_tutor_to_window(&w);
                w.set_status_message(SharedString::from(
                    "Study Buddy hidden. Re-enable anytime from the sidebar.",
                ));
            }
        });
    }
}

fn wire_tutor_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    wire_tutor_lifecycle_callbacks(win, state);
    wire_tutor_interaction_callbacks(win, state);
    wire_tutor_memory_callbacks(win, state);
}

fn wire_tutor_lifecycle_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_open_tutor(move || {
            let mut guard = lock_state(&st);
            let Some(job) = guard.jobs.get(guard.selected_job).cloned() else {
                return;
            };
            let Ok(layout) = guard.data_dir.job(&job.job_id) else {
                return;
            };
            let pres = TutorPresentation::from_buddy(guard.study_buddy);
            match TutorSession::open(&guard.data_dir, &layout, pres, None, true) {
                Ok(session) => {
                    let opener = session.opener();
                    guard.tutor_transcript = vec![format!("Tutor: {}", opener.message)];
                    guard.tutor_session = Some(session);
                    guard.tutor_pending_preview = None;
                }
                Err(err) => {
                    guard.tutor_transcript = vec![format!("Tutor unavailable: {err}")];
                }
            }
            if let Some(w) = weak.upgrade() {
                guard.sync_tutor_to_window(&w);
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_close_tutor(move || {
            let mut guard = lock_state(&st);
            guard.tutor_session = None;
            guard.tutor_pending_preview = None;
            if let Some(w) = weak.upgrade() {
                guard.sync_tutor_to_window(&w);
            }
        });
    }
}

fn wire_tutor_interaction_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_tutor_action(move |action| {
            let mut guard = lock_state(&st);
            let intent = match action.as_str() {
                "hint" => TutorIntent::Hint,
                "example" => TutorIntent::WorkedExample,
                "practice" => TutorIntent::Practice,
                "switch" => TutorIntent::SwitchApproach,
                "stop" => TutorIntent::Stop,
                _ => return,
            };
            if let Some(session) = guard.tutor_session.as_mut() {
                let reply = session.respond(intent);
                guard
                    .tutor_transcript
                    .push(format!("Tutor: {}", reply.message));
            }
            if let Some(w) = weak.upgrade() {
                guard.sync_tutor_to_window(&w);
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_tutor_submit_input(move |input| {
            let clean = input.trim().to_owned();
            if clean.is_empty() {
                return;
            }
            let mut guard = lock_state(&st);
            if guard.tutor_session.is_some() {
                guard.tutor_transcript.push(format!("You: {clean}"));
                let reply = if let Some(rest) = clean.strip_prefix("explain ") {
                    guard
                        .tutor_session
                        .as_mut()
                        .map(|s| s.respond(TutorIntent::ExplainStep(rest.to_owned())))
                } else {
                    guard
                        .tutor_session
                        .as_mut()
                        .map(|s| s.respond(TutorIntent::AnswerAttempt(clean)))
                };
                if let Some(reply) = reply {
                    guard
                        .tutor_transcript
                        .push(format!("Tutor: {}", reply.message));
                }
            }
            if let Some(w) = weak.upgrade() {
                w.set_tutor_input(SharedString::default());
                guard.sync_tutor_to_window(&w);
            }
        });
    }
}

fn wire_tutor_memory_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_tutor_continue_without_note(move || {
            let mut guard = lock_state(&st);
            if let Some(session) = guard.tutor_session.as_mut() {
                session.continue_without_note();
                guard
                    .tutor_transcript
                    .push("Tutor: Continuing this session without a saved study note.".into());
            }
            if let Some(w) = weak.upgrade() {
                guard.sync_tutor_to_window(&w);
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_tutor_delete_note(move || {
            let mut guard = lock_state(&st);
            let scope = guard
                .tutor_session
                .as_ref()
                .map(|s| (s.profile_id().to_owned(), s.course_id().to_owned()));
            if let Some((prof, course)) = scope {
                let _ = TutorNoteStore::new(&guard.data_dir).delete_note(&prof, &course);
                if let Some(session) = guard.tutor_session.as_mut() {
                    session.continue_without_note();
                }
                guard
                    .tutor_transcript
                    .push("Tutor: Deleted saved study note for this profile and class.".into());
            }
            if let Some(w) = weak.upgrade() {
                guard.sync_tutor_to_window(&w);
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_tutor_preview_save(move || {
            let mut guard = lock_state(&st);
            let Some(candidate) = guard
                .tutor_session
                .as_ref()
                .map(TutorSession::build_candidate_note)
            else {
                return;
            };
            let store = TutorNoteStore::new(&guard.data_dir);
            if let Ok(preview) = store.preview_save(candidate) {
                guard.tutor_pending_preview = Some(preview);
            }
            if let Some(w) = weak.upgrade() {
                guard.sync_tutor_to_window(&w);
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_tutor_approve_save(move || {
            let mut guard = lock_state(&st);
            let Some(preview) = guard.tutor_pending_preview.take() else {
                return;
            };
            let store = TutorNoteStore::new(&guard.data_dir);
            let status = match store.approve_save(&preview) {
                Ok(p) => {
                    guard.tutor_transcript.push(format!(
                        "Tutor: Saved study note privately to {}.",
                        p.display()
                    ));
                    "Saved study note privately.".into()
                }
                Err(e) => format!("Could not save tutor note: {e}"),
            };
            if let Some(w) = weak.upgrade() {
                guard.sync_tutor_to_window(&w);
                w.set_status_message(SharedString::from(status));
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_tutor_decline_save(move || {
            let mut guard = lock_state(&st);
            guard.tutor_pending_preview = None;
            guard
                .tutor_transcript
                .push("Tutor: Declined note save; keeping memory session-only.".into());
            if let Some(w) = weak.upgrade() {
                guard.sync_tutor_to_window(&w);
            }
        });
    }
}

fn course_role_from_index(idx: i32) -> CourseMaterialRole {
    match idx {
        0 => CourseMaterialRole::Syllabus,
        2 => CourseMaterialRole::LectureNotes,
        3 => CourseMaterialRole::FormulaSheet,
        4 => CourseMaterialRole::PriorWork,
        _ => CourseMaterialRole::Textbook,
    }
}

fn wire_course_studio_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_select_course(move |idx| {
            let mut guard = lock_state(&st);
            if let Ok(pos) = usize::try_from(idx)
                && pos < guard.courses.len()
            {
                guard.selected_course = pos;
                if let Some(w) = weak.upgrade() {
                    guard.sync_course_editor_to_window(&w);
                }
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_new_course(move || {
            let mut guard = lock_state(&st);
            let next_n = guard.courses.len() + 1;
            guard.selected_course = guard.courses.len();
            if let Some(w) = weak.upgrade() {
                w.set_selected_course_index(-1);
                w.set_course_edit_id(SharedString::from(format!("class-{next_n:02}")));
                w.set_course_edit_title(SharedString::default());
                w.set_course_edit_instructor(SharedString::default());
                w.set_course_edit_year(SharedString::default());
                w.set_course_edit_term(SharedString::default());
                w.set_course_edit_style(SharedString::default());
                w.set_course_edit_notes(SharedString::default());
                w.set_course_materials(ModelRc::new(VecModel::from(Vec::<SharedString>::new())));
                w.set_course_history(ModelRc::new(VecModel::from(Vec::<SharedString>::new())));
                w.set_status_message(SharedString::from(
                    "Enter class details and click Save Class.",
                ));
            }
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_save_course(move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let mut guard = lock_state(&st);
            let id = w.get_course_edit_id().trim().to_owned();
            let title = w.get_course_edit_title().trim().to_owned();
            if id.is_empty() || title.is_empty() {
                w.set_status_message(SharedString::from(
                    "Enter both a Class ID and Class Title before saving.",
                ));
                return;
            }
            let opt = |raw: SharedString| {
                let s = raw.trim().to_owned();
                if s.is_empty() { None } else { Some(s) }
            };
            let store = CourseStore::new(&guard.data_dir);
            let mut ctx = store
                .load(&id)
                .unwrap_or_else(|_| CourseContext::new(&id, &title));
            ctx.title = title;
            ctx.instructor = opt(w.get_course_edit_instructor());
            ctx.academic_year = opt(w.get_course_edit_year());
            ctx.term = opt(w.get_course_edit_term());
            ctx.default_style_guide = opt(w.get_course_edit_style());
            ctx.syllabus_notes = opt(w.get_course_edit_notes());
            let msg = match store.save(&ctx) {
                Ok(_) => {
                    guard.courses = load_courses(&guard.data_dir);
                    if let Some(pos) = guard.courses.iter().position(|c| c.id == id) {
                        guard.selected_course = pos;
                    }
                    format!("Saved class '{id}'.")
                }
                Err(err) => format!("Could not save class: {err}"),
            };
            guard.sync_courses_to_window(&w);
            w.set_status_message(SharedString::from(msg));
        });
    }

    wire_course_doc_callbacks(win, state);
    wire_course_remember_callback(win, state);
}

fn wire_course_doc_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_add_course_doc_path(move |raw_path| {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let path_str = raw_path.trim().to_owned();
            if path_str.is_empty() {
                w.set_status_message(SharedString::from(
                    "Enter or browse for a local document first.",
                ));
                return;
            }
            let course_id = w.get_course_edit_id().trim().to_owned();
            if course_id.is_empty() {
                w.set_status_message(SharedString::from("Save or select a class first."));
                return;
            }
            let role = course_role_from_index(w.get_course_doc_role_idx());
            let mut guard = lock_state(&st);
            let msg = match add_document_to_course(
                &guard.data_dir,
                &course_id,
                Path::new(&path_str),
                role,
            ) {
                Ok(ok) => {
                    guard.courses = load_courses(&guard.data_dir);
                    if let Some(pos) = guard.courses.iter().position(|c| c.id == course_id) {
                        guard.selected_course = pos;
                    }
                    w.set_course_doc_path(SharedString::default());
                    ok
                }
                Err(err) => format!("Could not add class document: {err}"),
            };
            guard.sync_courses_to_window(&w);
            w.set_status_message(SharedString::from(msg));
        });
    }

    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_browse_course_doc(move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let course_id = w.get_course_edit_id().trim().to_owned();
            if course_id.is_empty() {
                w.set_status_message(SharedString::from("Save or select a class first."));
                return;
            }
            let picked = pick_homework_files_native();
            if picked.is_empty() {
                return;
            }
            let role = course_role_from_index(w.get_course_doc_role_idx());
            let mut guard = lock_state(&st);
            let mut added = 0usize;
            let mut last_err = None;
            for path in picked {
                match add_document_to_course(&guard.data_dir, &course_id, &path, role) {
                    Ok(_) => added += 1,
                    Err(err) => last_err = Some(err),
                }
            }
            guard.courses = load_courses(&guard.data_dir);
            if let Some(pos) = guard.courses.iter().position(|c| c.id == course_id) {
                guard.selected_course = pos;
            }
            guard.sync_courses_to_window(&w);
            let msg = if let Some(err) = last_err {
                format!("Added {added} document(s); note: {err}")
            } else {
                format!("Added {added} document(s) to class '{course_id}'.")
            };
            w.set_status_message(SharedString::from(msg));
        });
    }
}

fn wire_course_remember_callback(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    {
        let st = Arc::clone(state);
        let weak = win.as_weak();
        win.on_remember_active_job_in_course(move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let mut guard = lock_state(&st);
            let Some(job) = guard.jobs.get(guard.selected_job) else {
                w.set_status_message(SharedString::from("No assignment selected to remember."));
                return;
            };
            let Some(course_id) = job.attached_course_id.clone() else {
                w.set_status_message(SharedString::from(
                    "Attach this assignment to a class first to remember it across future work.",
                ));
                return;
            };
            let job_id = job.job_id.clone();
            let store = CourseStore::new(&guard.data_dir);
            let msg = match guard
                .data_dir
                .job(&job_id)
                .map_err(|e| e.to_string())
                .and_then(|layout| {
                    store
                        .record_job_history(&course_id, &layout)
                        .map_err(|e| e.to_string())
                }) {
                Ok(entry) => {
                    if let (Ok(layout), Ok(course)) =
                        (guard.data_dir.job(&job_id), store.load(&course_id))
                        && let Ok(bind) = ProfileBind::read_from_job(&layout)
                    {
                        let year_tag = course
                            .academic_year
                            .as_deref()
                            .or(course.term.as_deref())
                            .unwrap_or("active");
                        let _ = ProfileStore::new(&guard.data_dir).record_learning_pattern(
                            &bind.profile_id,
                            &format!("{year_tag} {}: {}", course.title, entry.title),
                        );
                        guard.profiles = load_profiles(&guard.data_dir);
                        guard.sync_profiles_to_window(&w);
                    }
                    guard.courses = load_courses(&guard.data_dir);
                    guard.sync_courses_to_window(&w);
                    format!("Remembered '{}' in class '{course_id}'.", entry.title)
                }
                Err(err) => format!("Could not remember job in class: {err}"),
            };
            w.set_status_message(SharedString::from(msg));
        });
    }
}

/// Validates and persists the profile currently shown in `MainWindow`.
///
/// Returns `Err(explanation)` without modifying form fields when validation fails (for example,
/// control characters or over-length level text) so the user's unsaved draft is never discarded.
pub fn save_profile_from_window(guard: &mut GuiState, win: &MainWindow) -> Result<String, String> {
    let id = win.get_prof_id().trim().to_owned();
    let name = win.get_prof_name().trim().to_owned();
    if name.is_empty() {
        return Err("Enter a display name before saving the profile.".into());
    }
    let level_raw = win.get_prof_level().to_string();
    let level = EducationLevel::parse(&level_raw).map_err(|err| format!("Invalid level: {err}"))?;
    let opt = |raw: SharedString| {
        let t = raw.trim().to_owned();
        if t.is_empty() { None } else { Some(t) }
    };
    let check_optional_line = |label: &str, raw: SharedString| -> Result<String, String> {
        let s = raw.to_string();
        if s.chars().any(char::is_control) {
            return Err(format!("{label} cannot contain control characters."));
        }
        Ok(s.trim().to_owned())
    };
    let language = homeworky::profile::normalize_language_input(&check_optional_line(
        "Language",
        win.get_prof_language(),
    )?);
    let location = opt(win.get_prof_location());
    let mut locale = check_optional_line("Locale", win.get_prof_locale())?;
    let mut culture = check_optional_line("Culture", win.get_prof_culture())?;
    if let Some(ref loc_str) = location {
        let (inferred_loc, inferred_cult) =
            homeworky::profile::infer_locale_and_culture_from_location(loc_str, &language);
        if locale.is_empty() && !inferred_loc.is_empty() {
            locale = inferred_loc;
        }
        if culture.is_empty() && !inferred_cult.is_empty() {
            culture = inferred_cult;
        }
    }
    let store = ProfileStore::new(&guard.data_dir);
    let existing = store.load(&id).ok();
    let profile = Profile {
        id: id.clone(),
        name,
        level,
        language,
        location,
        locale,
        culture,
        course: opt(win.get_prof_course()),
        about_me: opt(win.get_prof_about_me()),
        personal_notes: existing
            .as_ref()
            .map_or_else(Vec::new, |e| e.personal_notes.clone()),
        learning_patterns: existing
            .as_ref()
            .map_or_else(Vec::new, |e| e.learning_patterns.clone()),
        style_guide: opt(win.get_prof_style_guide()),
        writing_preferences: opt(win.get_prof_writing_prefs()),
    };
    match store.save(&profile) {
        Ok(_) => {
            guard.profiles = load_profiles(&guard.data_dir);
            if let Some(pos) = guard.profiles.iter().position(|p| p.id == id) {
                guard.selected_profile = pos;
            }
            guard.pending_advance = None;
            win.set_draft_profile_id(SharedString::from(&id));
            Ok(format!("Saved profile '{id}'."))
        }
        Err(err) => Err(format!("Could not save profile: {err}")),
    }
}

/// Desktop application ID, equal to `StartupWMClass` in `assets/homeworky.desktop`.
pub const XDG_APP_ID: &str = "homeworky";

/// What the command line asks the desktop app to do.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct LaunchArgs {
    /// Data directory given with `--data-dir`.
    pub data_dir: Option<PathBuf>,
    /// Output directory given with `--render-screenshots`.
    pub screenshot_dir: Option<PathBuf>,
    /// Files to stage when the window opens.
    pub files: Vec<PathBuf>,
    /// Whether usage was requested.
    pub help: bool,
}

/// Parses the arguments after the program name. Anything that is not an option is a file to
/// stage, and everything after `--` is a file even when it starts with a dash.
pub fn parse_launch_args(
    args: impl IntoIterator<Item = std::ffi::OsString>,
) -> Result<LaunchArgs, String> {
    let mut out = LaunchArgs::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--data-dir") => {
                let value = args.next().ok_or("missing value for --data-dir")?;
                out.data_dir = Some(PathBuf::from(value));
            }
            Some("--render-screenshots") => {
                let value = args
                    .next()
                    .ok_or("missing value for --render-screenshots <dir>")?;
                out.screenshot_dir = Some(PathBuf::from(value));
            }
            Some("--help" | "-h") => out.help = true,
            Some("--") => {
                out.files.extend(args.by_ref().map(PathBuf::from));
            }
            Some(other) if other.starts_with('-') => {
                return Err(format!("unknown argument '{other}'"));
            }
            _ => out.files.push(PathBuf::from(arg)),
        }
    }
    Ok(out)
}

/// Launches the live native desktop window (Windows, macOS, Linux) with native icon
/// and OS drag-and-drop. `files` are staged for drop-and-cook, as if dropped on the window;
/// Linux launchers pass them for `Exec=homeworky-gui %F`.
pub fn run_native_gui(data_dir: DataDir, files: &[PathBuf]) -> Result<(), slint::PlatformError> {
    use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};

    if let Some(icon) = load_embedded_window_icon() {
        let _ = slint::BackendSelector::new()
            .with_winit_window_attributes_hook(move |attrs| {
                attrs.with_window_icon(Some(icon.clone()))
            })
            .select();
    }
    // Wayland matches a window to its desktop entry and icon by this ID (`StartupWMClass`).
    slint::set_xdg_app_id(XDG_APP_ID)?;

    let win = MainWindow::new()?;
    let state = Arc::new(Mutex::new(GuiState::load(data_dir)));
    lock_state(&state).sync_to_window(&win);
    wire_callbacks(&win, &state);

    let st_dnd = Arc::clone(&state);
    let weak_dnd = win.as_weak();
    win.window().on_winit_window_event(move |_window, event| {
        match event {
            WindowEvent::HoveredFile(_) => {
                if let Some(w) = weak_dnd.upgrade() {
                    w.set_drag_active(true);
                }
            }
            WindowEvent::HoveredFileCancelled => {
                if let Some(w) = weak_dnd.upgrade() {
                    w.set_drag_active(false);
                }
            }
            WindowEvent::DroppedFile(path) => {
                if let Some(w) = weak_dnd.upgrade() {
                    w.set_drag_active(false);
                    w.set_workspace_mode(1);
                    stage_paths_into_window(&st_dnd, &w, std::slice::from_ref(path));
                }
            }
            WindowEvent::Focused(false) => {
                if let Some(w) = weak_dnd.upgrade() {
                    w.invoke_voice_window_left();
                }
            }
            _ => {}
        }
        EventResult::Propagate
    });

    if !files.is_empty() {
        win.set_workspace_mode(1);
        stage_paths_into_window(&state, &win, files);
    }

    let result = win.run();
    let voice = lock_state(&state).voice.clone();
    voice.shut_down();
    result
}

fn load_embedded_window_icon() -> Option<slint::winit_030::winit::window::Icon> {
    static ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");
    let mut decoder = png::Decoder::new(std::io::Cursor::new(ICON_PNG));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let buf_len = reader.output_buffer_size()?;
    let mut buf = vec![0u8; buf_len];
    let info = reader.next_frame(&mut buf).ok()?;
    let pixels = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => pixels.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for &[r, g, b] in pixels.as_chunks::<3>().0 {
                out.extend_from_slice(&[r, g, b, 255]);
            }
            out
        }
        _ => return None,
    };
    slint::winit_030::winit::window::Icon::from_rgba(rgba, info.width, info.height).ok()
}

/// Renders real pixel-perfect 1280x800 PNG screenshots directly from the compiled Slint
/// `MainWindow` using Slint's pure-Rust `MinimalSoftwareWindow` renderer.
pub fn render_screenshots_to_dir(
    data_dir: &DataDir,
    out_dir: &Path,
) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    render_screenshots_impl(data_dir, out_dir, false, 100)
}

/// Renders the 6 canonical screenshots plus the 4 Issue #49 native Study Buddy showcase
/// screenshots (Light/Dark 4-character Picker, Pip Working, and Pip Attention + Reduced Motion).
pub fn render_screenshots_with_buddies_to_dir(
    data_dir: &DataDir,
    out_dir: &Path,
) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    render_screenshots_impl(data_dir, out_dir, true, 100)
}

/// Renders the gallery at a supported desktop scale, preserving logical layout.
pub fn render_scaled_gallery(
    data_dir: &DataDir,
    out_dir: &Path,
    percent: u16,
) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    if !matches!(percent, 100 | 125 | 150 | 175 | 200) {
        return Err("choose a scale of 100, 125, 150, 175 or 200 percent".into());
    }
    render_screenshots_impl(data_dir, out_dir, true, percent)
}

/// Renders one scaled deliverable reading screenshot for a given `(theme_mode, palette_mode)`
/// pair (`theme_mode`: `1`=Light, `2`=Dark; `palette_mode`: `0`=Studio, `1`=Paper & Ink).
pub fn render_palette_reading_sample(
    data_dir: &DataDir,
    out_png: &Path,
    percent: u16,
    theme_mode: i32,
    palette_mode: i32,
) -> Result<(u32, u32), Box<dyn std::error::Error>> {
    use slint::{PhysicalSize, Rgb8Pixel};

    if !matches!(percent, 100 | 125 | 150 | 175 | 200) {
        return Err("choose a scale of 100, 125, 150, 175 or 200 percent".into());
    }

    let window = headless_software_window();
    let width = 1280 * u32::from(percent) / 100;
    let height = 800 * u32::from(percent) / 100;

    if let Some(parent) = out_png.parent() {
        fs::create_dir_all(parent)?;
    }
    let win = MainWindow::new()?;
    win.window()
        .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
            scale_factor: f32::from(percent) / 100.0,
        });
    window.set_size(PhysicalSize::new(width, height));
    let state = Arc::new(Mutex::new(GuiState::load(data_dir.clone())));
    lock_state(&state).sync_to_window(&win);
    wire_callbacks(&win, &state);
    win.set_theme_mode(theme_mode);
    win.set_palette_mode(palette_mode);
    win.set_workspace_mode(0);
    win.set_job_tab(0);
    win.show()?;
    slint::platform::update_timers_and_animations();
    window.request_redraw();
    let mut pixels = vec![Rgb8Pixel::new(0, 0, 0); (width * height) as usize];
    window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, width as usize);
    });
    write_rgb_png(out_png, width, height, &pixels)?;
    Ok((width, height))
}

#[allow(clippy::too_many_lines)]
fn render_screenshots_impl(
    data_dir: &DataDir,
    out_dir: &Path,
    include_buddy_showcase: bool,
    percent: u16,
) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    use slint::{PhysicalSize, Rgb8Pixel};

    let window = headless_software_window();
    let width = 1280 * u32::from(percent) / 100;
    let height = 800 * u32::from(percent) / 100;

    fs::create_dir_all(out_dir)?;
    let win = MainWindow::new()?;
    win.window()
        .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
            scale_factor: f32::from(percent) / 100.0,
        });
    window.set_size(PhysicalSize::new(width, height));
    let state = Arc::new(Mutex::new(GuiState::load(data_dir.clone())));
    lock_state(&state).sync_to_window(&win);
    wire_callbacks(&win, &state);
    win.show()?;

    let mut written = Vec::new();
    let mut capture = |name: &str| -> Result<(), Box<dyn std::error::Error>> {
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        let mut pixels = vec![Rgb8Pixel::new(0, 0, 0); (width * height) as usize];
        window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, width as usize);
        });
        let path = out_dir.join(name);
        write_rgb_png(&path, width, height, &pixels)?;
        written.push(path);
        Ok(())
    };

    // 1. Dark Theme - Rendered Markdown Document
    win.set_palette_mode(0);
    win.set_theme_mode(2);
    win.set_workspace_mode(0);
    win.set_job_tab(0);
    capture("gui-dark-deliverable.png")?;

    // 2. Dark Theme - Handoff & QA (ALCE Citation Support, Effective Level, Digest Reuse)
    win.set_theme_mode(2);
    win.set_workspace_mode(0);
    win.set_job_tab(1);
    capture("gui-dark-handoff-qa.png")?;

    // 3. Light Theme - Drag-and-Drop New Assignment + Level Override + Live Progress
    populate_demo_drop_and_cook(&win);
    capture("gui-light-drop-cook.png")?;

    // 4. Light Theme - Personal Profile & Style Studio (Free-Text Level & Route Disclosure)
    win.set_is_cooking(false);
    win.set_theme_mode(1);
    win.set_workspace_mode(2);
    capture("gui-light-profile.png")?;

    // 5. Dark Theme - Study Guide & Quick Lessons (15 min + inline expanded disclosure + Pip Study Buddy)
    win.set_theme_mode(2);
    win.set_workspace_mode(0);
    win.set_job_tab(2);
    {
        let mut guard = lock_state(&state);
        guard.guide_slice = 1;
        guard.expanded_disclosures.insert(0);
        guard.study_buddy = StudyBuddy::Pip;
        guard.sync_active_job(&win);
        guard.sync_study_buddy_to_window(&win);
    }
    capture("gui-dark-quick-lessons.png")?;

    // 6. Light Theme - Local-First Routes, Spend-Cap Controls, and Optional Study Buddy Picker
    win.set_theme_mode(1);
    win.set_workspace_mode(3);
    win.set_config_local_url(SharedString::from("http://127.0.0.1:11434"));
    win.set_config_run_cap_usd(SharedString::from("0.50"));
    win.set_config_week_cap_usd(SharedString::from("5.00"));
    win.set_pending_policy_route(SharedString::default());
    win.set_routes(ModelRc::new(VecModel::from(demo_route_rows())));
    {
        let mut guard = lock_state(&state);
        guard.study_buddy = StudyBuddy::Off;
        guard.sync_study_buddy_to_window(&win);
    }
    capture("gui-light-routes.png")?;

    if include_buddy_showcase {
        // 7. Light Theme - Discoverable Study Buddy Picker showing all 4 pixel-art characters
        win.set_theme_mode(1);
        win.set_workspace_mode(0);
        win.set_job_tab(0);
        win.set_is_cooking(false);
        {
            let mut guard = lock_state(&state);
            guard.study_buddy = StudyBuddy::Pip;
            guard.buddy_controller.set_reduced_motion(false);
            guard.sync_study_buddy_to_window(&win);
        }
        win.set_show_buddy_picker_modal(true);
        capture("gui-buddy-picker-light.png")?;

        // 8. Dark Theme - Discoverable Study Buddy Picker
        win.set_theme_mode(2);
        capture("gui-buddy-picker-dark.png")?;
        win.set_show_buddy_picker_modal(false);

        // 9. Light Theme - Pip in Working pose beside active drafting view
        populate_demo_drop_and_cook(&win);
        {
            let mut guard = lock_state(&state);
            guard.study_buddy = StudyBuddy::Pip;
            guard.buddy_controller.set_reduced_motion(false);
            guard.sync_study_buddy_to_window(&win);
        }
        capture("gui-buddy-working-light.png")?;

        // 10. Dark Theme - Pip in Attention + Reduced Motion static state
        win.set_is_cooking(false);
        win.set_theme_mode(2);
        win.set_workspace_mode(0);
        win.set_job_tab(1);
        {
            let mut guard = lock_state(&state);
            let sel = guard.selected_job;
            if let Some(job) = guard.jobs.get_mut(sel) {
                job.has_refusal = true;
            }
            guard.study_buddy = StudyBuddy::Pip;
            guard.buddy_controller.set_reduced_motion(true);
            guard.sync_study_buddy_to_window(&win);
        }
        capture("gui-buddy-attention-dark.png")?;
    }

    Ok(written)
}

fn populate_demo_drop_and_cook(win: &MainWindow) {
    win.set_theme_mode(1);
    win.set_workspace_mode(1);
    win.set_is_cooking(true);
    win.set_cooking_stage(4);
    win.set_cooking_label(SharedString::from("Stage 4/9 - build"));
    win.set_cooking_detail(SharedString::from(
        "Drafting sections pitched to Alex Rivera (10th grade honors, APA)...",
    ));
    win.set_draft_level_override(SharedString::from("10th grade honors"));
    win.set_draft_route_context_preview(SharedString::from(
        "Shared with route: level '10th grade honors', locale en-US, style APA. Local only: About You.",
    ));
    win.set_staged_files(ModelRc::new(VecModel::from(vec![
        StagedFileRow {
            name: SharedString::from("urban-green-roofs-prompt.md"),
            kind_label: SharedString::from("Markdown"),
            role_label: SharedString::from("Assignment"),
        },
        StagedFileRow {
            name: SharedString::from("chapter-4-urban-ecology.pdf"),
            kind_label: SharedString::from("PDF"),
            role_label: SharedString::from("Reading"),
        },
        StagedFileRow {
            name: SharedString::from("prior-sample-essay.txt"),
            kind_label: SharedString::from("Text"),
            role_label: SharedString::from("Prior Example"),
        },
    ])));
    win.set_draft_job_id(SharedString::from("green-roofs-essay"));
    win.set_draft_model_id(SharedString::from("qwen2.5:14b"));
    win.set_available_models_hint(SharedString::from(
        "Detected local models: qwen2.5:14b, llama3.3:8b",
    ));
    win.set_draft_prompt(SharedString::from(
        "Write a 500-word essay analyzing municipal green roofs, citing at least two local studies and addressing retrofit cost counterarguments.",
    ));
}

fn demo_route_rows() -> Vec<RouteRow> {
    vec![
        RouteRow {
            id: SharedString::from("local-openai"),
            kind: SharedString::from("local"),
            billing: SharedString::from("local"),
            status: SharedString::from("Ready"),
            ready: true,
            enabled: true,
            can_toggle: false,
            detail: SharedString::from("http://127.0.0.1:11434 (loopback)"),
            models: SharedString::from("qwen2.5:14b, llama3.3:8b"),
        },
        RouteRow {
            id: SharedString::from("codex"),
            kind: SharedString::from("cli-harness"),
            billing: SharedString::from("subscription"),
            status: SharedString::from("Opt-in required"),
            ready: false,
            enabled: false,
            can_toggle: true,
            detail: SharedString::from("codex on PATH (--ephemeral --sandbox read-only)"),
            models: SharedString::default(),
        },
        RouteRow {
            id: SharedString::from("claude"),
            kind: SharedString::from("cli-harness"),
            billing: SharedString::from("subscription"),
            status: SharedString::from("Opt-in required"),
            ready: false,
            enabled: false,
            can_toggle: true,
            detail: SharedString::from("claude on PATH (DISABLE_TELEMETRY=1)"),
            models: SharedString::default(),
        },
        RouteRow {
            id: SharedString::from("openrouter"),
            kind: SharedString::from("openrouter"),
            billing: SharedString::from("metered"),
            status: SharedString::from("Not found"),
            ready: false,
            enabled: false,
            can_toggle: true,
            detail: SharedString::from("env:OPENROUTER_API_KEY (unset; spend caps required)"),
            models: SharedString::default(),
        },
    ]
}

fn write_rgb_png(
    path: &Path,
    width: u32,
    height: u32,
    pixels: &[slint::Rgb8Pixel],
) -> Result<(), Box<dyn std::error::Error>> {
    let file = fs::File::create(path)?;
    let w = std::io::BufWriter::new(file);
    let mut encoder = png::Encoder::new(w, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    let mut raw = Vec::with_capacity(pixels.len() * 3);
    for p in pixels {
        raw.push(p.r);
        raw.push(p.g);
        raw.push(p.b);
    }
    writer.write_image_data(&raw)?;
    Ok(())
}
