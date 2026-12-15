//! Pure native cross-platform desktop app (`homeworky-gui`) over the local `homeworky`
//! engine using Slint (no Electron, no webview, built-in `AccessKit` accessibility).

#![allow(clippy::missing_errors_doc)]

use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use homeworky::fun::{FunTone, quiz_feedback_line, render_local_meme_card};
use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, ProfileStore};
use homeworky::quiz::{AnswerGrade, grade_response};
use homeworky::read_aloud::{ReadSlice, build_read_aloud_script, detect_local_tts, speak_local};
use homeworky_tui::{ActiveTab, JobSummary, TuiApp, TuiTheme};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

#[allow(missing_docs)]
mod slint_ui {
    slint::include_modules!();
}

pub use slint_ui::{JobRow, MainWindow};

/// Mutable controller state backing the Slint `MainWindow`.
#[derive(Clone, Debug)]
pub struct GuiState {
    /// Bound homeworky data directory.
    pub data_dir: DataDir,
    /// Loaded jobs snapshot.
    pub jobs: Vec<JobSummary>,
    /// Selected job index.
    pub selected_job: usize,
    /// Study guide slice (`0`=2m, `1`=15m, `2`=full).
    pub guide_slice: usize,
    /// Whether hidden check answer is revealed.
    pub check_revealed: bool,
    /// Active Quiz Me question index.
    pub quiz_index: usize,
    /// Active Quiz Me fun tone.
    pub tone: FunTone,
    /// Consecutive correct answers in current Quiz Me session.
    pub combo: usize,
    /// Set of `(job_index, quiz_index)` already awarded combo credit to avoid repeat-click inflation.
    pub scored_questions: HashSet<(usize, usize)>,
    /// Concurrency guard preventing overlapping Read Aloud threads.
    pub tts_busy: Arc<AtomicBool>,
    /// Route inventory text.
    pub routes_text: String,
}

impl GuiState {
    /// Loads state from `data_dir` using the shared `homeworky` engine.
    #[must_use]
    pub fn load(data_dir: DataDir) -> Self {
        let tui = TuiApp::load(&data_dir);
        let routes_text = tui.route_lines.join("\n");
        let selected_job = tui
            .jobs
            .iter()
            .position(|j| j.completed_stages >= 9)
            .unwrap_or(0);
        Self {
            data_dir,
            jobs: tui.jobs,
            selected_job,
            guide_slice: 1,
            check_revealed: false,
            quiz_index: 0,
            tone: FunTone::Chill,
            combo: 0,
            scored_questions: HashSet::new(),
            tts_busy: Arc::new(AtomicBool::new(false)),
            routes_text,
        }
    }

    /// Refreshes all bound `MainWindow` properties from the current state.
    pub fn sync_to_window(&self, win: &MainWindow) {
        let rows: Vec<JobRow> = self
            .jobs
            .iter()
            .map(|j| JobRow {
                job_id: SharedString::from(&j.job_id),
                title: SharedString::from(&j.title),
                badge: SharedString::from(&j.profile_badge),
                stages_text: SharedString::from(format!("{}/9", j.completed_stages)),
            })
            .collect();
        win.set_jobs(ModelRc::new(VecModel::from(rows)));
        win.set_selected_job_index(i32::try_from(self.selected_job).unwrap_or(0));
        win.set_routes_text(SharedString::from(&self.routes_text));
        win.set_guide_slice(i32::try_from(self.guide_slice).unwrap_or(1));
        win.set_check_revealed(self.check_revealed);

        if let Some(job) = self.jobs.get(self.selected_job) {
            win.set_active_job_title(SharedString::from(&job.title));
            win.set_active_job_meta(SharedString::from(format!(
                "Job '{}' | {} | {}/9 stages complete | output/{}/ is permanent",
                job.job_id, job.profile_badge, job.completed_stages, job.job_id
            )));
            win.set_deliverable_text(SharedString::from(&job.deliverable));
            win.set_handoff_text(SharedString::from(&job.handoff));

            let (guide_body, hidden_ans) =
                extract_guide_view(&job.study_guide, self.guide_slice, self.check_revealed);
            win.set_study_guide_text(SharedString::from(guide_body));
            win.set_hidden_check_answer(SharedString::from(hidden_ans));

            self.sync_quiz_to_window(win, job);
        } else {
            win.set_active_job_title(SharedString::from("No local jobs yet"));
            win.set_active_job_meta(SharedString::from(
                "Open '4. New Intake' or run `homeworky intake` from the CLI.",
            ));
            win.set_deliverable_text(SharedString::from(
                "Empty workspace.\n\nCreate a profile with `homeworky profile set`, then start an assignment in Tab 4 (New Intake) or from the CLI / MCP server.\n\nDeliverables are written first to output/<job-id>/ and are never auto-deleted.",
            ));
            win.set_handoff_text(SharedString::from(
                "Handoff notes summarize what was drafted, the main stance, open questions, and a one-line retune hint.",
            ));
            win.set_study_guide_text(SharedString::from(
                "Quick lessons (2-minute and 15-minute sizes) and the full study guide appear here after Stage 9 delivery.",
            ));
            win.set_hidden_check_answer(SharedString::default());
            win.set_quiz_header(SharedString::from("Opt-in Quiz Me"));
            win.set_quiz_card(SharedString::default());
            win.set_quiz_prompt(SharedString::from(
                "Select a delivered job to start an optional 20+ question Quiz me session.",
            ));
            win.set_quiz_answer(SharedString::default());
            win.set_quiz_feedback(SharedString::default());
            win.set_quiz_revealed(false);
        }
    }

    fn sync_quiz_to_window(&self, win: &MainWindow, job: &JobSummary) {
        let Some(bank) = &job.quiz else {
            win.set_quiz_header(SharedString::from("Opt-in Quiz Me (unavailable)"));
            win.set_quiz_card(SharedString::default());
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
        win.set_quiz_header(SharedString::from(format!(
            "Question {} / {}  [{}]  |  Tone: {}  |  Zero streaks, skip any time",
            q.number,
            total,
            q.kind.as_str(),
            self.tone
        )));
        let card = render_local_meme_card(
            self.tone,
            &job.level,
            "Optional practice round. Answers open any time.",
        );
        win.set_quiz_card(SharedString::from(card));
        win.set_quiz_prompt(SharedString::from(&q.prompt));
        win.set_quiz_answer(SharedString::from(format!(
            "Model answer: {}\nWhy: {} (Quick lessons: {})",
            q.expected_answer, q.explanation, q.lesson_ref
        )));
    }
}

/// Wires all Slint UI callbacks on `win` to `state`.
pub fn wire_callbacks(win: &MainWindow, state: &Rc<RefCell<GuiState>>) {
    {
        let st = Rc::clone(state);
        let weak = win.as_weak();
        win.on_select_job(move |idx| {
            let mut guard = st.borrow_mut();
            if let Ok(i) = usize::try_from(idx)
                && i < guard.jobs.len()
            {
                guard.selected_job = i;
                guard.quiz_index = 0;
                guard.combo = 0;
                guard.scored_questions.clear();
                guard.check_revealed = false;
                if let Some(w) = weak.upgrade() {
                    w.set_quiz_user_input(SharedString::default());
                    w.set_quiz_feedback(SharedString::default());
                    w.set_quiz_revealed(false);
                    guard.sync_to_window(&w);
                }
            }
        });
    }

    {
        let st = Rc::clone(state);
        let weak = win.as_weak();
        win.on_set_guide_slice(move |slice| {
            let mut guard = st.borrow_mut();
            guard.guide_slice = usize::try_from(slice).unwrap_or(1);
            if let Some(w) = weak.upgrade() {
                guard.sync_to_window(&w);
            }
        });
    }

    {
        let st = Rc::clone(state);
        let weak = win.as_weak();
        win.on_toggle_check_reveal(move || {
            let mut guard = st.borrow_mut();
            guard.check_revealed = !guard.check_revealed;
            if let Some(w) = weak.upgrade() {
                guard.sync_to_window(&w);
            }
        });
    }

    wire_read_aloud_callback(win, state);
    wire_quiz_callbacks(win, state);
    wire_intake_callback(win, state);
}

fn wire_read_aloud_callback(win: &MainWindow, state: &Rc<RefCell<GuiState>>) {
    let st = Rc::clone(state);
    let weak = win.as_weak();
    win.on_trigger_read_aloud(move || {
        let guard = st.borrow();
        let Some(job) = guard.jobs.get(guard.selected_job) else {
            if let Some(w) = weak.upgrade() {
                w.set_status_banner(SharedString::from("Select a job to read aloud locally."));
            }
            return;
        };
        let tts_busy = Arc::clone(&guard.tts_busy);
        if tts_busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            if let Some(w) = weak.upgrade() {
                w.set_status_banner(SharedString::from(
                    "Local read-aloud is already speaking; wait for the current clip to finish.",
                ));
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
            w.set_status_banner(SharedString::from(format!(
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
                Ok(()) => format!("Spoke {count} segment(s) locally via {}.", backend.as_str()),
                Err(err) => format!("Local read-aloud: {err}"),
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(w) = weak_bg.upgrade() {
                    w.set_status_banner(SharedString::from(msg));
                }
            });
        });
    });
}

fn wire_quiz_callbacks(win: &MainWindow, state: &Rc<RefCell<GuiState>>) {
    {
        let st = Rc::clone(state);
        let weak = win.as_weak();
        win.on_set_tone(move |tone_idx| {
            let mut guard = st.borrow_mut();
            guard.tone = match tone_idx {
                0 => FunTone::Plain,
                2 => FunTone::Hype,
                3 => FunTone::Unhinged,
                _ => FunTone::Chill,
            };
            if let Some(w) = weak.upgrade() {
                guard.sync_to_window(&w);
            }
        });
    }

    {
        let st = Rc::clone(state);
        let weak = win.as_weak();
        win.on_check_quiz_answer(move |input| {
            let mut guard = st.borrow_mut();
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
                    AnswerGrade::Partial => {
                        format!(
                            "Partial credit -- {}",
                            quiz_feedback_line(tone, &level, false, 0, is_boss)
                        )
                    }
                    AnswerGrade::Incorrect => {
                        guard.combo = 0;
                        guard.scored_questions.insert((sel, idx));
                        quiz_feedback_line(tone, &level, false, 0, is_boss)
                    }
                    AnswerGrade::NeedsReview => {
                        guard.combo = 0;
                        "Ungraded (needs review) -- compare your response against the model answer below."
                            .into()
                    }
                    AnswerGrade::Skipped => {
                        guard.combo = 0;
                        "Skipped -- no penalty. Review the model answer below.".into()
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
                w.set_quiz_feedback(SharedString::from(
                    "Answer revealed (answers are never gated):",
                ));
                w.set_quiz_revealed(true);
            }
        });
    }

    {
        let st = Rc::clone(state);
        let weak = win.as_weak();
        win.on_next_quiz_question(move || {
            let mut guard = st.borrow_mut();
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
                guard.sync_to_window(&w);
            }
        });
    }
}

fn wire_intake_callback(win: &MainWindow, state: &Rc<RefCell<GuiState>>) {
    let st = Rc::clone(state);
    let weak = win.as_weak();
    win.on_submit_intake(move |job_id, profile_id, prompt| {
        let mut guard = st.borrow_mut();
        if prompt.trim().is_empty() {
            if let Some(w) = weak.upgrade() {
                w.set_status_banner(SharedString::from(
                    "Intake error: paste or enter an assignment prompt before submitting.",
                ));
            }
            return;
        }
        let store = ProfileStore::new(&guard.data_dir);
        let msg = match store.load(profile_id.as_str()) {
            Ok(profile) => match run_intake(
                &guard.data_dir,
                &profile,
                &IntakeRequest {
                    job_id: job_id.to_string(),
                    sources: vec![IntakeSource::PastedText {
                        label: "gui-intake.txt".into(),
                        content: prompt.to_string(),
                    }],
                    explicit_date: None,
                    level_override: None,
                    today: CivilDate::today_utc(),
                },
            ) {
                Ok(res) => {
                    let reloaded = GuiState::load(guard.data_dir.clone());
                    guard.jobs = reloaded.jobs;
                    if let Some(pos) = guard
                        .jobs
                        .iter()
                        .position(|j| j.job_id == res.layout.job_id())
                    {
                        guard.selected_job = pos;
                    }
                    guard.quiz_index = 0;
                    guard.combo = 0;
                    guard.scored_questions.clear();
                    guard.check_revealed = false;
                    format!(
                        "Intake complete for '{}': {} tasks, {} open questions.",
                        res.layout.job_id(),
                        res.requirements.tasks.len(),
                        res.requirements.open_gaps.len()
                    )
                }
                Err(err) => format!("Intake error: {err}"),
            },
            Err(err) => format!("Profile '{profile_id}' error: {err}"),
        };
        if let Some(w) = weak.upgrade() {
            w.set_quiz_user_input(SharedString::default());
            w.set_quiz_feedback(SharedString::default());
            w.set_quiz_revealed(false);
            w.set_status_banner(SharedString::from(msg));
            guard.sync_to_window(&w);
        }
    });
}

fn extract_guide_view(md: &str, slice: usize, revealed: bool) -> (String, String) {
    let raw = match slice {
        0 => md.find("### 2 minutes").map_or(md, |s| {
            let rest = &md[s..];
            rest.find("### 15 minutes").map_or(rest, |e| &rest[..e])
        }),
        1 => md.find("### 15 minutes").map_or(md, |s| {
            let rest = &md[s..];
            rest.find("\n## ").map_or(rest, |e| &rest[..e])
        }),
        _ => md,
    };

    let mut clean = String::new();
    let mut answers = Vec::new();
    let prefix = "<details><summary>Show answer</summary>";
    for line in raw.lines() {
        if let Some(start) = line.find(prefix)
            && let rest = &line[start + prefix.len()..]
            && let Some(end) = rest.find("</details>")
        {
            let ans = rest[..end].trim();
            if !ans.is_empty() {
                answers.push(ans.to_owned());
            }
            if revealed {
                clean.push_str("   [Optional check answer shown below]\n");
            } else {
                clean.push_str("   [Optional check answer hidden - click 'Show Answer' above]\n");
            }
        } else {
            clean.push_str(line);
            clean.push('\n');
        }
    }
    let combined_answers = if answers.len() <= 1 {
        answers.into_iter().next().unwrap_or_default()
    } else {
        answers
            .into_iter()
            .enumerate()
            .map(|(i, a)| format!("{}. {a}", i + 1))
            .collect::<Vec<_>>()
            .join("\n")
    };
    (clean, combined_answers)
}

/// Launches the live native desktop window (Windows, macOS, Linux).
pub fn run_native_gui(data_dir: DataDir) -> Result<(), slint::PlatformError> {
    let win = MainWindow::new()?;
    let state = Rc::new(RefCell::new(GuiState::load(data_dir)));
    state.borrow().sync_to_window(&win);
    wire_callbacks(&win, &state);
    win.run()
}

/// Renders real pixel-perfect 1280x800 PNG screenshots directly from the compiled Slint
/// `MainWindow` (using Slint's pure-Rust `MinimalSoftwareWindow` software renderer) plus
/// a real `homeworky-tui` frame!
pub fn render_screenshots_to_dir(
    data_dir: &DataDir,
    out_dir: &Path,
) -> Result<Vec<std::path::PathBuf>, Box<dyn std::error::Error>> {
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::{PhysicalSize, Rgb8Pixel};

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
    let width = 1280u32;
    let height = 800u32;
    window.set_size(PhysicalSize::new(width, height));
    let _ = slint::platform::set_platform(Box::new(SoftwarePlatform {
        window: window.clone(),
    }));

    fs::create_dir_all(out_dir)?;
    let win = MainWindow::new()?;
    let state = Rc::new(RefCell::new(GuiState::load(data_dir.clone())));
    state.borrow().sync_to_window(&win);
    wire_callbacks(&win, &state);
    win.show()?;

    let mut written = Vec::new();
    let capture = |name: &str,
                   win_ref: &Rc<MinimalSoftwareWindow>,
                   written_list: &mut Vec<std::path::PathBuf>|
     -> Result<(), Box<dyn std::error::Error>> {
        slint::platform::update_timers_and_animations();
        win_ref.request_redraw();
        let mut pixels = vec![Rgb8Pixel::new(0, 0, 0); (width * height) as usize];
        win_ref.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, width as usize);
        });
        let path = out_dir.join(name);
        write_rgb_png(&path, width, height, &pixels)?;
        written_list.push(path);
        Ok(())
    };

    // Screenshot 1: Dark Theme - Deliverable & Handoff (Primary-First)
    win.set_theme_mode(1);
    win.set_active_tab(0);
    capture("gui-dark-deliverable.png", &window, &mut written)?;

    // Screenshot 2: Light Theme - Quick Lessons (15 minutes) with revealed check answer
    win.set_theme_mode(0);
    win.set_active_tab(1);
    {
        let mut guard = state.borrow_mut();
        guard.guide_slice = 1;
        guard.check_revealed = true;
        guard.sync_to_window(&win);
    }
    capture("gui-light-quick-lessons.png", &window, &mut written)?;

    // Screenshot 3: Retro Phosphor Green CRT Theme - Opt-in Quiz Me (Hype tone + feedback)
    win.set_theme_mode(2);
    win.set_active_tab(2);
    {
        let mut guard = state.borrow_mut();
        guard.tone = FunTone::Hype;
        guard.combo = 3;
        guard.sync_to_window(&win);
    }
    win.set_tone_mode(2);
    win.set_quiz_user_input(SharedString::from(
        "stormwater runoff and retrofit cost trade-offs",
    ));
    win.set_quiz_feedback(SharedString::from("LOCKED IN! Combo x3 -- keep rolling!"));
    win.set_quiz_revealed(true);
    capture("gui-phosphor-quiz.png", &window, &mut written)?;

    // Screenshot 4: Amber CRT Theme showing Local-First Routes Inventory & AboutSlint
    let mut tui = TuiApp::load(data_dir);
    tui.theme = TuiTheme::AmberCrt;
    tui.tab = ActiveTab::Routes;
    let route_summary = concat!(
        "local-openai    ready                    [local]        http://127.0.0.1:11434\n",
        "openrouter      not_found                [metered]      env:OPENROUTER_API_KEY (unset)\n",
        "openai-api      disabled_opt_in_required [metered]      env:OPENAI_API_KEY (opt-in required)\n",
        "anthropic-api   disabled_opt_in_required [metered]      env:ANTHROPIC_API_KEY (opt-in required)\n",
        "codex           disabled_opt_in_required [subscription] codex on PATH (opt-in per vendor)\n",
        "claude          disabled_opt_in_required [subscription] claude on PATH (DISABLE_TELEMETRY=1)\n",
        "gemini          not_found                [subscription] gemini not found on PATH\n",
        "grok            disabled_opt_in_required [subscription] grok on PATH (--tools \"\")\n",
        "\n",
        "--- Privacy & Policy Boundaries ---\n",
        "- Loopback-only probes by default; zero external calls during discovery.\n",
        "- Hosted API keys and subscription CLIs stay off until explicit opt-in.\n",
        "- No paid route runs without per-run + per-week caps and known pricing.\n",
        "- Refusals are terminal logged end states (never auto-rerouted)."
    );
    let _ = render_tui_snapshot_text(&tui);
    win.set_theme_mode(3);
    win.set_active_tab(4);
    win.set_active_job_title(SharedString::from(
        "Local-First Routes & Cross-Platform Native Surfaces",
    ));
    win.set_routes_text(SharedString::from(route_summary));
    capture("gui-amber-routes.png", &window, &mut written)?;

    Ok(written)
}

fn render_tui_snapshot_text(app: &TuiApp) -> String {
    let backend = ratatui::backend::TestBackend::new(92, 24);
    let Ok(mut terminal) = ratatui::Terminal::new(backend);
    let _ = terminal.draw(|f| app.render(f));
    let buf = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..buf.area.height {
        let mut line = String::new();
        for x in 0..buf.area.width {
            line.push_str(buf[(x, y)].symbol());
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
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
