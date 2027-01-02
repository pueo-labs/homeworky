//! Keyboard-first terminal UI (`homeworky-tui`) built over the local `homeworky` engine.
//!
//! Features:
//! - Reads directly from `homeworky`'s `DataDir` (`work/`, `output/`, `profiles/`).
//! - Four visual themes (`Dark`, `Light`, `Phosphor Green CRT`, `Amber CRT`) toggled with `t`.
//! - Five views (`1`-`5` or `Tab`): Jobs Dashboard, Deliverable & Handoff, Quick Lessons
//!   & Study Guide, Opt-in Quiz Me (with tone dial `m` and click/key-to-reveal answers),
//!   and Local Routes Inventory.
//! - Clear empty and error states; never gates the deliverable behind optional learning aids.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::time::Duration;

use homeworky::adaptive::{StageDigestManifest, read_adaptive_decisions};
use homeworky::coherence::read_coherence_summary;
use homeworky::courses::read_course_bind_summary;
use homeworky::fun::{FunTone, StudyBuddy, render_local_meme_card};
use homeworky::harness::read_harness_session;
use homeworky::math::markdown_math_to_unicode;
use homeworky::passages::{
    ClaimSupportStatus, read_citation_support_summary, read_claim_check_sheet,
};
use homeworky::paths::DataDir;
use homeworky::profile::{EducationLevel, ProfileBind};
use homeworky::quiz::{QuizBank, generate_quiz_bank};
use homeworky::retention::Config;
use homeworky::routes::{SystemProbeEnv, detect_routes};
use homeworky::schema::Requirements;
use homeworky::sources::read_source_records;
use homeworky::synthesis::read_conflict_resolution_summary;
use homeworky::tutor::{TutorIntent, TutorPresentation, TutorSession};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph, Tabs, Wrap};

/// Visual theme for the TUI (defaulting to Dark; includes Light + CRT themes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TuiTheme {
    /// Clean dark theme.
    #[default]
    Dark,
    /// Clean high-contrast light theme.
    Light,
    /// Retro phosphor green CRT terminal theme.
    PhosphorGreen,
    /// Retro amber CRT terminal theme.
    AmberCrt,
}

impl TuiTheme {
    /// Cycles to the next theme.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::PhosphorGreen,
            Self::PhosphorGreen => Self::AmberCrt,
            Self::AmberCrt => Self::Dark,
        }
    }

    /// Human-readable theme name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::PhosphorGreen => "Phosphor Green CRT",
            Self::AmberCrt => "Amber CRT",
        }
    }

    /// Palette `(bg, fg, accent, muted, border)`.
    #[must_use]
    pub const fn palette(self) -> (Color, Color, Color, Color, Color) {
        match self {
            Self::Dark => (
                Color::Rgb(15, 23, 42),
                Color::Rgb(226, 232, 240),
                Color::Rgb(56, 189, 248),
                Color::Rgb(148, 163, 184),
                Color::Rgb(51, 65, 85),
            ),
            Self::Light => (
                Color::Rgb(248, 250, 252),
                Color::Rgb(15, 23, 42),
                Color::Rgb(37, 99, 235),
                Color::Rgb(100, 116, 139),
                Color::Rgb(203, 213, 225),
            ),
            Self::PhosphorGreen => (
                Color::Rgb(5, 17, 10),
                Color::Rgb(74, 246, 108),
                Color::Rgb(134, 255, 160),
                Color::Rgb(34, 150, 62),
                Color::Rgb(22, 92, 42),
            ),
            Self::AmberCrt => (
                Color::Rgb(18, 12, 4),
                Color::Rgb(255, 176, 0),
                Color::Rgb(255, 210, 90),
                Color::Rgb(176, 118, 12),
                Color::Rgb(102, 68, 10),
            ),
        }
    }
}

/// Active screen tab inside the TUI.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActiveTab {
    /// Jobs list & pipeline stage overview.
    #[default]
    Dashboard,
    /// Primary deliverable & handoff viewer.
    Deliverable,
    /// Study guide & Quick lessons (2-min / 15-min / full).
    StudyGuide,
    /// Opt-in Quiz me player (20+ questions, fewer up to grade 5, fun tone dial).
    QuizMe,
    /// Read-only local-first route inventory.
    Routes,
}

impl ActiveTab {
    /// All tabs in display order.
    pub const ALL: [Self; 5] = [
        Self::Dashboard,
        Self::Deliverable,
        Self::StudyGuide,
        Self::QuizMe,
        Self::Routes,
    ];

    /// Numeric index (`0..5`).
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Dashboard => 0,
            Self::Deliverable => 1,
            Self::StudyGuide => 2,
            Self::QuizMe => 3,
            Self::Routes => 4,
        }
    }

    /// Display label.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Dashboard => "1:Jobs",
            Self::Deliverable => "2:Deliverable",
            Self::StudyGuide => "3:Quick Lessons",
            Self::QuizMe => "4:Quiz Me",
            Self::Routes => "5:Routes",
        }
    }

    /// Advances to the next tab.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Dashboard => Self::Deliverable,
            Self::Deliverable => Self::StudyGuide,
            Self::StudyGuide => Self::QuizMe,
            Self::QuizMe => Self::Routes,
            Self::Routes => Self::Dashboard,
        }
    }
}

/// Loaded snapshot of one job for display in the TUI.
#[derive(Clone, Debug)]
pub struct JobSummary {
    /// Job identifier.
    pub job_id: String,
    /// Assignment title.
    pub title: String,
    /// Profile level & locale summary.
    pub profile_badge: String,
    /// Detailed effective level, provenance source, and any conflict note.
    pub effective_level_detail: String,
    /// Attached per-class context summary line, if bound.
    pub course_bind_line: String,
    /// Summary of job-relevant context shared with routes versus kept local.
    pub route_context_summary: String,
    /// ALCE citation-support summary line (`notes/citation-support.json`).
    pub citation_support_line: String,
    /// Claim Check Sheet counts line (`total / unsupported / uncited`).
    pub claim_check_line: String,
    /// The "Check these first" list of the handoff, one line per item.
    pub check_first: Vec<String>,
    /// Pi-style A+ harness session summary line (`harness-session.jsonl`).
    pub harness_session_line: String,
    /// Cross-section document coherence summary line (`notes/coherence-report.json`).
    pub coherence_line: String,
    /// Epistemic conflict-resolution audit summary line (`notes/conflict-resolution.json`).
    pub conflict_resolution_line: String,
    /// Whether `references.bib` or `references.csl.json` exists in `output/<job-id>/`.
    pub has_citation_exports: bool,
    /// Potential duplicate/syndicated source pair warning line (`detect_echo_corroboration`).
    pub echo_warnings_line: String,
    /// Portable Nemalo evidence token count line (`extract_nemalo_evidence_refs`).
    pub nemalo_evidence_line: String,
    /// Input-digest reuse and adaptive decision log summary line.
    pub adaptive_status_line: String,
    /// Bound profile education level (`Unspecified` when unbound or blank).
    pub level: EducationLevel,
    /// Number of completed stages (`0..=9`).
    pub completed_stages: usize,
    /// Deliverable Markdown body.
    pub deliverable: String,
    /// Handoff note body.
    pub handoff: String,
    /// Study guide body (with Quick lessons).
    pub study_guide: String,
    /// Generated opt-in Quiz bank (20 or more questions, fewer up to grade 5).
    pub quiz: Option<QuizBank>,
}

/// Stateful TUI model testable headlessly with `ratatui::backend::TestBackend`.
#[derive(Clone, Debug)]
pub struct TuiApp {
    /// Active theme.
    pub theme: TuiTheme,
    /// Active tab.
    pub tab: ActiveTab,
    /// Loaded jobs from `DataDir`.
    pub jobs: Vec<JobSummary>,
    /// Selected job index.
    pub selected_job: usize,
    /// Vertical scroll offset for Markdown panels.
    pub scroll: u16,
    /// Active Quick lessons filter (`0`=2 min, `1`=15 min, `2`=Full guide).
    pub guide_slice: usize,
    /// Whether hidden check answers are revealed in Study Guide / Quiz Me.
    pub reveal_answer: bool,
    /// Current question index in opt-in Quiz Me.
    pub quiz_index: usize,
    /// Fun tone dial for Quiz Me.
    pub tone: FunTone,
    /// Optional Study Buddy badge displayed in the footer (`Off` by default).
    pub study_buddy: StudyBuddy,
    /// Animation frame tick for subtle ASCII buddy blink in the footer.
    pub buddy_tick: u64,
    /// Route inventory lines displayed in Tab 5.
    pub route_lines: Vec<String>,
    /// Stored data directory for reloading and optional Study Buddy tutor sessions.
    pub data_dir: DataDir,
    /// Whether the interactive Study Buddy tutor drawer is open inside Study Guide.
    pub tutor_active: bool,
    /// Active optional Study Buddy tutor session (never gates deliverable or Quiz Me).
    pub tutor_session: Option<TutorSession>,
    /// Transcript lines rendered inside the TUI Study Tutor drawer.
    pub tutor_log: Vec<String>,
    /// Whether the learner is typing a free-text tutor response (`i` -> `Enter`).
    pub tutor_input_mode: bool,
    /// Buffered learner input when `tutor_input_mode` is active.
    pub tutor_input_buf: String,
    /// Status banner message.
    pub status_message: String,
}

impl TuiApp {
    /// Loads all jobs and local route inventory from `data_dir`.
    #[must_use]
    pub fn load(data_dir: &DataDir) -> Self {
        let config = Config::load_or_default(data_dir).unwrap_or_default();
        let theme = match config.ui_theme.as_deref() {
            Some("light") => TuiTheme::Light,
            Some("green") => TuiTheme::PhosphorGreen,
            Some("amber") => TuiTheme::AmberCrt,
            _ => TuiTheme::Dark,
        };
        let tone = match config.fun_tone.as_deref() {
            Some("plain") => FunTone::Plain,
            Some("hype") => FunTone::Hype,
            Some("unhinged") => FunTone::Unhinged,
            _ => FunTone::Chill,
        };
        let study_buddy = config
            .study_buddy
            .as_deref()
            .map_or(StudyBuddy::Off, StudyBuddy::parse);
        let jobs = scan_jobs(data_dir, tone);
        let inv = detect_routes(&SystemProbeEnv, &config, None, Duration::from_millis(400));
        let route_lines = inv
            .routes
            .iter()
            .map(|r| {
                format!(
                    "{:<14} {:<24} [{}] {}",
                    r.id,
                    r.status.as_str(),
                    r.billing.as_str(),
                    r.detail
                )
            })
            .collect();
        let status_message = if jobs.is_empty() {
            "No jobs yet. Run `homeworky intake` to start a job.".into()
        } else {
            format!(
                "Loaded {} job(s). Deliverable comes first; Quick lessons & Quiz me are optional.",
                jobs.len()
            )
        };
        Self {
            theme,
            tab: ActiveTab::Dashboard,
            jobs,
            selected_job: 0,
            scroll: 0,
            guide_slice: 0,
            reveal_answer: false,
            quiz_index: 0,
            tone,
            study_buddy,
            buddy_tick: 0,
            route_lines,
            data_dir: data_dir.clone(),
            tutor_active: false,
            tutor_session: None,
            tutor_log: Vec::new(),
            tutor_input_mode: false,
            tutor_input_buf: String::new(),
            status_message,
        }
    }

    /// Saves the active theme and Quiz tone preferences into `<data-dir>/config.json`.
    pub fn save_prefs(&self, data_dir: &DataDir) {
        if let Ok(mut config) = Config::load_or_default(data_dir) {
            config.ui_theme = Some(
                match self.theme {
                    TuiTheme::Light => "light",
                    TuiTheme::Dark => "dark",
                    TuiTheme::PhosphorGreen => "green",
                    TuiTheme::AmberCrt => "amber",
                }
                .into(),
            );
            config.fun_tone = Some(
                match self.tone {
                    FunTone::Plain => "plain",
                    FunTone::Chill => "chill",
                    FunTone::Hype => "hype",
                    FunTone::Unhinged => "unhinged",
                }
                .into(),
            );
            config.study_buddy = Some(self.study_buddy.as_str().into());
            let _ = config.save(data_dir);
        }
    }

    /// Reloads jobs and route inventory from `data_dir`, preserving the active theme, tab,
    /// tone dial, and previously selected job ID when still present.
    pub fn reload(&mut self, data_dir: &DataDir) {
        let prev_job_id = self.current_job().map(|j| j.job_id.clone());
        let fresh = Self::load(data_dir);
        self.jobs = fresh.jobs;
        self.route_lines = fresh.route_lines;
        self.selected_job = prev_job_id
            .and_then(|id| self.jobs.iter().position(|j| j.job_id == id))
            .unwrap_or(0)
            .min(self.jobs.len().saturating_sub(1));
        self.scroll = 0;
        self.reveal_answer = false;
        self.status_message = format!("Reloaded {} job(s) from disk.", self.jobs.len());
    }

    /// Returns the currently selected job, if any.
    #[must_use]
    pub fn current_job(&self) -> Option<&JobSummary> {
        self.jobs.get(self.selected_job)
    }

    fn switch_tab(&mut self, tab: ActiveTab) {
        self.tab = tab;
        self.scroll = 0;
        self.reveal_answer = false;
    }

    /// Handles one logical navigation key. Returns `true` when the user requests quit (`q`).
    /// Processes a single character key command; returns `true` if the user wants to quit.
    pub fn handle_key(&mut self, key: char) -> bool {
        if self.tutor_active && self.tab == ActiveTab::StudyGuide {
            if self.tutor_input_mode {
                if !key.is_control() {
                    self.tutor_input_buf.push(key);
                }
                return false;
            }
            if self.handle_tutor_key(key) {
                return false;
            }
        }
        match key {
            'q' | 'Q' => return true,
            't' | 'T' => {
                self.theme = self.theme.next();
                self.status_message = format!("Theme: {}", self.theme.label());
            }
            '\t' => self.switch_tab(self.tab.next()),
            '1' => self.switch_tab(ActiveTab::Dashboard),
            '2' => self.switch_tab(ActiveTab::Deliverable),
            '3' => self.switch_tab(ActiveTab::StudyGuide),
            '4' => self.switch_tab(ActiveTab::QuizMe),
            '5' => self.switch_tab(ActiveTab::Routes),
            'j' => {
                if self.tab == ActiveTab::Dashboard && !self.jobs.is_empty() {
                    self.selected_job = (self.selected_job + 1) % self.jobs.len();
                    self.quiz_index = 0;
                    self.reveal_answer = false;
                    self.reset_tutor();
                } else {
                    self.scroll = self.scroll.saturating_add(2);
                }
            }
            'k' => {
                if self.tab == ActiveTab::Dashboard && !self.jobs.is_empty() {
                    self.selected_job = (self.selected_job + self.jobs.len() - 1) % self.jobs.len();
                    self.quiz_index = 0;
                    self.reveal_answer = false;
                    self.reset_tutor();
                } else {
                    self.scroll = self.scroll.saturating_sub(2);
                }
            }
            's' => {
                self.guide_slice = (self.guide_slice + 1) % 3;
                self.scroll = 0;
                self.reveal_answer = false;
            }
            ' ' => {
                self.reveal_answer = !self.reveal_answer;
            }
            'n' => {
                if let Some(job) = self.current_job()
                    && let Some(q) = &job.quiz
                    && !q.questions.is_empty()
                {
                    self.quiz_index = (self.quiz_index + 1) % q.questions.len();
                    self.scroll = 0;
                    self.reveal_answer = false;
                }
            }
            'p' => {
                if let Some(job) = self.current_job()
                    && let Some(q) = &job.quiz
                    && !q.questions.is_empty()
                {
                    self.quiz_index = (self.quiz_index + q.questions.len() - 1) % q.questions.len();
                    self.scroll = 0;
                    self.reveal_answer = false;
                }
            }
            'm' => {
                self.tone = match self.tone {
                    FunTone::Plain => FunTone::Chill,
                    FunTone::Chill => FunTone::Hype,
                    FunTone::Hype => FunTone::Unhinged,
                    FunTone::Unhinged => FunTone::Plain,
                };
                self.status_message = format!("Fun tone: {}", self.tone);
            }
            'b' | 'B' => {
                self.study_buddy = StudyBuddy::from_index((self.study_buddy.index() + 1) % 5);
                self.status_message = if self.study_buddy == StudyBuddy::Off {
                    "Study Buddy: Off".into()
                } else {
                    format!(
                        "Study Buddy: {} ({})",
                        self.study_buddy.display_name(),
                        self.study_buddy.role_tagline()
                    )
                };
            }
            'u' | 'U' if self.tab == ActiveTab::StudyGuide => {
                self.toggle_tutor();
            }
            _ => {}
        }
        false
    }

    fn reset_tutor(&mut self) {
        self.tutor_active = false;
        self.tutor_session = None;
        self.tutor_log.clear();
        self.tutor_input_mode = false;
        self.tutor_input_buf.clear();
    }

    /// Toggles the optional interactive Study Buddy tutor drawer in Tab 3 (`StudyGuide`).
    pub fn toggle_tutor(&mut self) {
        if self.tutor_active {
            self.tutor_active = false;
            self.tutor_input_mode = false;
            self.status_message = "Study Tutor hidden.".into();
            return;
        }
        let Some(job_id) = self.current_job().map(|j| j.job_id.clone()) else {
            self.status_message = "Select a job first to open Study Tutor.".into();
            return;
        };
        let Ok(layout) = self.data_dir.job(&job_id) else {
            return;
        };
        let pres = TutorPresentation::from_buddy(self.study_buddy);
        match TutorSession::open(&self.data_dir, &layout, pres, None, true) {
            Ok(session) => {
                let opener = session.opener();
                self.tutor_log.clear();
                if let Some(banner) = &opener.resurface_banner {
                    self.tutor_log.push(banner.clone());
                }
                self.tutor_log.push(format!("Tutor: {}", opener.message));
                self.tutor_session = Some(session);
                self.tutor_active = true;
                self.status_message =
                    "Study Tutor ready (h hint | e example | p practice | w switch | i answer | x stop).".into();
            }
            Err(err) => {
                self.status_message = format!("Study Tutor unavailable: {err}");
            }
        }
    }

    fn handle_tutor_key(&mut self, key: char) -> bool {
        match key {
            'u' | 'U' => {
                self.toggle_tutor();
                true
            }
            'h' => self.dispatch_tutor_intent(TutorIntent::Hint),
            'e' => self.dispatch_tutor_intent(TutorIntent::WorkedExample),
            'p' => self.dispatch_tutor_intent(TutorIntent::Practice),
            'w' => self.dispatch_tutor_intent(TutorIntent::SwitchApproach),
            'x' => self.dispatch_tutor_intent(TutorIntent::Stop),
            'n' => {
                if let Some(session) = self.tutor_session.as_mut() {
                    session.continue_without_note();
                    self.tutor_log
                        .push("Tutor: Continuing without any saved study note.".into());
                }
                true
            }
            'i' => {
                self.tutor_input_mode = true;
                self.tutor_input_buf.clear();
                self.status_message =
                    "Type answer or 'explain <why>' and press Enter (Esc cancels).".into();
                true
            }
            _ => false,
        }
    }

    fn dispatch_tutor_intent(&mut self, intent: TutorIntent) -> bool {
        let Some(session) = self.tutor_session.as_mut() else {
            return false;
        };
        let reply = session.respond(intent);
        self.tutor_log.push(format!("Tutor: {}", reply.message));
        if reply.stopped {
            self.status_message = "Study Tutor stopped cleanly.".into();
        }
        true
    }

    /// Submits the buffered learner response in `tutor_input_mode` on Enter.
    pub fn submit_tutor_input(&mut self) {
        let text = self.tutor_input_buf.trim().to_owned();
        self.tutor_input_buf.clear();
        self.tutor_input_mode = false;
        if text.is_empty() {
            return;
        }
        self.tutor_log.push(format!("You: {text}"));
        let intent = if let Some(rest) = text.strip_prefix("explain ") {
            TutorIntent::ExplainStep(rest.to_owned())
        } else {
            TutorIntent::AnswerAttempt(text)
        };
        let _ = self.dispatch_tutor_intent(intent);
    }

    /// Deletes the last character when typing a tutor response in `tutor_input_mode`.
    pub fn backspace_tutor_input(&mut self) {
        if self.tutor_input_mode {
            self.tutor_input_buf.pop();
        }
    }

    /// Exits `tutor_input_mode` cleanly on Esc without quitting the TUI.
    pub fn cancel_tutor_input(&mut self) {
        self.tutor_input_mode = false;
        self.tutor_input_buf.clear();
    }

    /// Renders the complete TUI frame onto `frame`.
    pub fn render(&self, frame: &mut Frame<'_>) {
        let (bg, fg, accent, muted, border) = self.theme.palette();
        let base_style = Style::default().bg(bg).fg(fg);
        let area = frame.area();
        frame.render_widget(Block::default().style(base_style), area);

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(10),
                Constraint::Length(3),
            ])
            .split(area);

        self.render_header(frame, chunks[0], accent, muted, border, base_style);
        match self.tab {
            ActiveTab::Dashboard => {
                self.render_dashboard(frame, chunks[1], accent, muted, border, base_style);
            }
            ActiveTab::Deliverable => {
                self.render_deliverable(frame, chunks[1], accent, border, base_style);
            }
            ActiveTab::StudyGuide => {
                self.render_study_guide(frame, chunks[1], accent, border, base_style);
            }
            ActiveTab::QuizMe => {
                self.render_quiz(frame, chunks[1], accent, muted, border, base_style);
            }
            ActiveTab::Routes => {
                self.render_routes(frame, chunks[1], accent, border, base_style);
            }
        }
        self.render_footer(frame, chunks[2], accent, muted, border, base_style);
    }

    fn render_header(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        accent: Color,
        muted: Color,
        border: Color,
        base: Style,
    ) {
        let titles: Vec<Line<'_>> = ActiveTab::ALL
            .iter()
            .map(|t| Line::from(Span::raw(t.title())))
            .collect();
        let tabs = Tabs::new(titles)
            .select(self.tab.index())
            .style(base.fg(muted))
            .highlight_style(
                Style::default()
                    .fg(accent)
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
            )
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(border))
                    .title(Span::styled(
                        format!(" homeworky TUI | Theme: {} ", self.theme.label()),
                        Style::default().fg(accent).add_modifier(Modifier::BOLD),
                    )),
            );
        frame.render_widget(tabs, area);
    }

    fn render_dashboard(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        accent: Color,
        muted: Color,
        border: Color,
        base: Style,
    ) {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(38), Constraint::Percentage(62)])
            .split(area);

        let items: Vec<ListItem<'_>> = if self.jobs.is_empty() {
            vec![ListItem::new(
                "No jobs found. Run `homeworky intake` to begin.",
            )]
        } else {
            self.jobs
                .iter()
                .enumerate()
                .map(|(i, j)| {
                    let marker = if i == self.selected_job { "> " } else { "  " };
                    let style = if i == self.selected_job {
                        Style::default().fg(accent).add_modifier(Modifier::BOLD)
                    } else {
                        base
                    };
                    ListItem::new(format!(
                        "{marker}{} [{}/9] {}",
                        j.job_id, j.completed_stages, j.profile_badge
                    ))
                    .style(style)
                })
                .collect()
        };
        let list = List::new(items).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(border))
                .title(" Local Jobs (j/k to select) ")
                .style(base),
        );
        frame.render_widget(list, cols[0]);

        let detail_text = self.current_job().map_or_else(
            || {
                "Empty workspace.\n\nQuick start:\n1. homeworky profile set me --name \"Your Name\" --level \"first-year apprentice\"\n2. homeworky intake --job essay-1 --profile me --file prompt.txt\n3. homeworky run essay-1 --model gemma4:e2b\n\nOutput is always a draft to consider. Deliverable comes first."
                    .to_owned()
            },
            format_dashboard_job_detail,
        );
        let detail = Paragraph::new(detail_text)
            .wrap(Wrap { trim: false })
            .style(base.fg(if self.jobs.is_empty() {
                muted
            } else {
                base.fg.unwrap_or(Color::White)
            }))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(border))
                    .title(" Selected Job & Handoff ")
                    .style(base),
            );
        frame.render_widget(detail, cols[1]);
    }

    fn render_deliverable(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        accent: Color,
        border: Color,
        base: Style,
    ) {
        let body = self.current_job().map_or_else(
            || "No deliverable selected. Run a job first.".into(),
            |j| markdown_math_to_unicode(&j.deliverable),
        );
        let para = Paragraph::new(body)
            .scroll((self.scroll, 0))
            .wrap(Wrap { trim: false })
            .style(base)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(border))
                    .title(Span::styled(
                        " Deliverable (Draft to Consider | j/k scroll) ",
                        Style::default().fg(accent).add_modifier(Modifier::BOLD),
                    )),
            );
        frame.render_widget(para, area);
    }

    fn render_study_guide(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        accent: Color,
        border: Color,
        base: Style,
    ) {
        let slice_label = match self.guide_slice {
            0 => "2 minutes",
            1 => "15 minutes",
            _ => "Full study guide",
        };
        let raw = self.current_job().map_or_else(
            || "No study guide available for this job yet.".into(),
            |j| {
                let slice_text = markdown_math_to_unicode(&slice_study_guide(
                    &j.study_guide,
                    self.guide_slice,
                    self.reveal_answer,
                ));
                format!(
                    "{slice_text}\n\n---\nOptional tutor: press `u` here or run `homeworky tutor {}`.",
                    j.job_id
                )
            },
        );
        if self.tutor_active {
            let split = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
                .split(area);
            let para = Paragraph::new(raw)
                .scroll((self.scroll, 0))
                .wrap(Wrap { trim: false })
                .style(base)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(border))
                        .title(Span::styled(
                            format!(
                                " Study Guide & Quick Lessons [{slice_label}] (u: hide tutor) "
                            ),
                            Style::default().fg(accent).add_modifier(Modifier::BOLD),
                        )),
                );
            frame.render_widget(para, split[0]);
            self.render_tutor_panel(frame, split[1], accent, border, base);
            return;
        }
        let para = Paragraph::new(raw)
            .scroll((self.scroll, 0))
            .wrap(Wrap { trim: false })
            .style(base)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(border))
                    .title(Span::styled(
                        format!(" Study Guide & Quick Lessons [{slice_label}] (s: size | Space: reveal | u: tutor) "),
                        Style::default().fg(accent).add_modifier(Modifier::BOLD),
                    )),
            );
        frame.render_widget(para, area);
    }

    fn render_tutor_panel(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        accent: Color,
        border: Color,
        base: Style,
    ) {
        let (approach, stats_suffix) = self.tutor_session.as_ref().map_or_else(
            || ("Number Line", String::from("Mastery: Novice 25%, ~1d")),
            |s| {
                let m = s.mastery();
                let ped = s.last_pedagogical_audit().map_or(String::new(), |a| {
                    format!(" | Pedagogy {}/5", a.score_of_five())
                });
                (
                    s.approach().display_name(),
                    format!(
                        "Mastery: {} {}%, ~{}d{ped}",
                        m.mastery_band().display_name(),
                        m.probability_pct(),
                        m.recommended_review_days()
                    ),
                )
            },
        );
        let mut body = self.tutor_log.join("\n");
        if self.tutor_input_mode {
            let _ = write!(body, "\n> {}_", self.tutor_input_buf);
        } else {
            body.push_str("\n[Keys: h hint | e example | p practice | w switch | i answer | n no-note | x stop | u hide]");
        }
        let panel = Paragraph::new(body)
            .wrap(Wrap { trim: false })
            .style(base)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(border))
                    .title(Span::styled(
                        format!(" Study Tutor ({approach} | {stats_suffix}) "),
                        Style::default().fg(accent).add_modifier(Modifier::BOLD),
                    )),
            );
        frame.render_widget(panel, area);
    }

    fn render_quiz(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        accent: Color,
        muted: Color,
        border: Color,
        base: Style,
    ) {
        let content = if let Some(job) = self.current_job()
            && let Some(bank) = &job.quiz
            && let Some(q) = bank.questions.get(self.quiz_index)
        {
            let card = render_local_meme_card(
                self.tone,
                &job.level,
                "Optional practice round. Space reveals answer; n for next.",
            );
            let answer_block = if self.reveal_answer {
                format!(
                    "\n[Answer]\n{}\n\n[Why]\n{} (Quick lessons: {})",
                    q.expected_answer, q.explanation, q.lesson_ref
                )
            } else {
                "\n[Answer hidden - press Space to reveal (never gated)]".into()
            };
            format!(
                "{card}\n\nQuestion {}/{} [{}] (Tone: {})\n\n{}{answer_block}",
                q.number,
                bank.questions.len(),
                q.kind.as_str(),
                self.tone,
                q.prompt
            )
        } else {
            "Select a job to launch opt-in Quiz me (20+ mixed questions, fewer up to grade 5, zero streaks).".into()
        };
        let para = Paragraph::new(content)
            .wrap(Wrap { trim: false })
            .scroll((self.scroll, 0))
            .style(if self.current_job().is_some() {
                base
            } else {
                base.fg(muted)
            })
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(border))
                    .title(Span::styled(
                        " Opt-in Quiz Me (Space: reveal | n: next | m: tone) ",
                        Style::default().fg(accent).add_modifier(Modifier::BOLD),
                    )),
            );
        frame.render_widget(para, area);
    }

    fn render_routes(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        accent: Color,
        border: Color,
        base: Style,
    ) {
        let body = if self.route_lines.is_empty() {
            "No routes probed.".into()
        } else {
            self.route_lines.join("\n")
        };
        let para = Paragraph::new(body)
            .wrap(Wrap { trim: false })
            .scroll((self.scroll, 0))
            .style(base)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(border))
                    .title(Span::styled(
                        " Local-First Routes (Read-Only Probe) ",
                        Style::default().fg(accent).add_modifier(Modifier::BOLD),
                    )),
            );
        frame.render_widget(para, area);
    }

    fn render_footer(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        accent: Color,
        muted: Color,
        border: Color,
        base: Style,
    ) {
        let mut spans = vec![
            Span::styled(
                " Keys: ",
                Style::default().fg(accent).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "1-5/Tab views | j/k move | t theme | s guide | Space reveal | n/p quiz | m tone | b buddy | r reload | q quit  ",
                Style::default().fg(muted),
            ),
        ];
        if self.study_buddy != StudyBuddy::Off {
            let blink = self.buddy_tick.is_multiple_of(12) && self.buddy_tick > 0;
            spans.push(Span::styled(
                format!("[{}]  ", self.study_buddy.tui_badge(blink)),
                Style::default().fg(accent).add_modifier(Modifier::BOLD),
            ));
        }
        spans.push(Span::raw(&self.status_message));
        let line = Line::from(spans);
        let footer = Paragraph::new(line).style(base).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(border)),
        );
        frame.render_widget(footer, area);
    }
}

fn scan_jobs(data_dir: &DataDir, tone: FunTone) -> Vec<JobSummary> {
    let mut ids = Vec::new();
    for root in [data_dir.work_root(), data_dir.output_root().to_path_buf()] {
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                if entry.path().is_dir()
                    && let Some(name) = entry.file_name().to_str()
                    && !ids.iter().any(|existing| existing == name)
                {
                    ids.push(name.to_owned());
                }
            }
        }
    }
    ids.sort();
    ids.into_iter()
        .filter_map(|id| load_tui_job_summary(data_dir, id, tone))
        .collect()
}

#[allow(clippy::too_many_lines)]
fn load_tui_job_summary(data_dir: &DataDir, id: String, tone: FunTone) -> Option<JobSummary> {
    let layout = data_dir.job(&id).ok()?;
    let reqs = Requirements::read_from_file(&layout.requirements_path()).ok();
    let bind = ProfileBind::read_from_job(&layout).ok();
    let title = reqs
        .as_ref()
        .map_or_else(|| id.clone(), |r| r.title.clone());
    let has_delivered = layout.output_dir().join("deliverable.md").is_file()
        || layout.output_dir().join("filled-draft.md").is_file();
    let profile_badge = bind.as_ref().map_or_else(
        || {
            if has_delivered && !layout.work_dir().exists() {
                "delivered (work pruned)".into()
            } else {
                "unbound".into()
            }
        },
        |b| {
            let lvl = b.level_resolution().short_badge();
            if b.locale.trim().is_empty() {
                lvl
            } else {
                format!("{lvl} / {}", b.locale)
            }
        },
    );
    let effective_level_detail = bind.as_ref().map_or_else(
        || "Effective level: unspecified".into(),
        |b| b.level_resolution().summary_line(),
    );
    let route_context_summary = bind.as_ref().map_or_else(
        || "Shared with route: none (no profile bound).".into(),
        |b| {
            b.route_context_disclosure(
                reqs.as_ref()
                    .and_then(|r| r.format_rules.citation_style.as_deref()),
            )
            .summary_text()
        },
    );
    let level = bind
        .as_ref()
        .map_or(EducationLevel::Unspecified, |b| b.effective_level().clone());
    let deliverable = fs::read_to_string(layout.output_dir().join("deliverable.md"))
        .or_else(|_| fs::read_to_string(layout.output_dir().join("filled-draft.md")))
        .or_else(|_| fs::read_to_string(layout.draft_dir().join("full-draft.md")))
        .unwrap_or_else(|_| "Not drafted yet. Run `homeworky run` to generate.".into());
    let handoff = fs::read_to_string(layout.handoff_path())
        .unwrap_or_else(|_| "Handoff will appear after Stage 9 delivery.".into());
    let study_guide = fs::read_to_string(layout.study_guide_path())
        .unwrap_or_else(|_| "Study guide & Quick lessons will appear after Stage 9.".into());
    let sources = read_source_records(&layout.sources_path()).unwrap_or_default();
    let quiz = match (reqs.as_ref(), bind.as_ref()) {
        (Some(r), Some(b)) => Some(generate_quiz_bank(&id, r, b, &sources, &deliverable, tone)),
        _ => None,
    };
    let completed = count_tui_completed_stages(&layout, has_delivered);
    let citation_support_line =
        read_citation_support_summary(&layout).map_or_else(String::new, |cs| cs.one_line_summary());
    let claim_sheet = read_claim_check_sheet(&layout);
    let claim_check_line = if claim_sheet.is_empty() {
        String::new()
    } else {
        let unsupported = claim_sheet
            .iter()
            .filter(|r| {
                matches!(
                    r.status,
                    ClaimSupportStatus::UnsupportedClaim | ClaimSupportStatus::UnknownSourceId
                )
            })
            .count();
        let uncited = claim_sheet
            .iter()
            .filter(|r| r.status == ClaimSupportStatus::UncitedFactualClaim)
            .count();
        format!(
            "{} claim(s) ({unsupported} unsupported, {uncited} uncited)",
            claim_sheet.len()
        )
    };
    let harness_entries = read_harness_session(&layout);
    let harness_session_line = if harness_entries.is_empty() {
        String::new()
    } else {
        let turns = harness_entries.iter().map(|e| e.turn).max().unwrap_or(0);
        let tools = harness_entries
            .iter()
            .filter(|e| e.kind == "tool_call")
            .count();
        format!("{turns} turn(s), {tools} tool call(s) logged")
    };
    let coherence_line = read_coherence_summary(&layout).unwrap_or_default();
    let conflict_resolution_line = read_conflict_resolution_summary(&layout).unwrap_or_default();
    let has_citation_exports = layout.output_dir().join("references.bib").is_file()
        || layout.output_dir().join("references.csl.json").is_file();
    let echo_count =
        homeworky::passages::detect_echo_corroboration(layout.work_dir(), &sources).len();
    let echo_warnings_line = if echo_count > 0 {
        format!("{echo_count} potential duplicate/syndicated source pair(s)")
    } else {
        String::new()
    };
    let nemalo_count = homeworky::sources::extract_nemalo_evidence_refs(&sources).len();
    let nemalo_evidence_line = if nemalo_count > 0 {
        format!("{nemalo_count} portable token(s)")
    } else {
        String::new()
    };
    let adaptive_status_line = tui_adaptive_status_line(&layout);
    let course_bind_line =
        read_course_bind_summary(&layout).map_or_else(String::new, |cb| cb.status_line());
    Some(JobSummary {
        job_id: id,
        title,
        profile_badge,
        effective_level_detail,
        course_bind_line,
        route_context_summary,
        citation_support_line,
        claim_check_line,
        check_first: homeworky::trust::TrustReport::read(&layout).map_or_default(|t| t.lines()),
        harness_session_line,
        coherence_line,
        conflict_resolution_line,
        has_citation_exports,
        echo_warnings_line,
        nemalo_evidence_line,
        adaptive_status_line,
        level,
        completed_stages: completed.min(9),
        deliverable,
        handoff,
        study_guide,
        quiz,
    })
}

fn tui_adaptive_status_line(layout: &homeworky::paths::JobLayout) -> String {
    let digest = StageDigestManifest::read_from_job(layout).map(|m| m.combined_digest());
    let decisions = read_adaptive_decisions(layout).len();
    match (digest, decisions) {
        (Some(d), 0) => format!("Digest-verified resume ({}...)", &d[..d.len().min(12)]),
        (Some(d), n) => format!(
            "Digest-verified ({}...) | {n} adaptive step(s)",
            &d[..d.len().min(12)]
        ),
        (None, n) if n > 0 => format!("Adaptive steps recorded: {n}"),
        (None, _) => String::new(),
    }
}

fn count_tui_completed_stages(layout: &homeworky::paths::JobLayout, has_delivered: bool) -> usize {
    if has_delivered {
        return 9;
    }
    let mut c = 0;
    if layout.requirements_path().is_file() {
        c += 1;
    }
    if layout.sources_path().is_file() {
        c += 1;
    }
    if layout.outline_path().is_file() {
        c += 1;
    }
    if layout.draft_dir().join("full-draft.md").is_file() {
        c += 2;
    }
    if layout.qa_report_path().is_file() {
        c += 2;
    }
    c
}

fn slice_study_guide(md: &str, slice: usize, reveal: bool) -> String {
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
    let mut out = String::new();
    let prefix = "<details><summary>Show answer</summary>";
    for line in raw.lines() {
        if let Some(start) = line.find(prefix)
            && let rest = &line[start + prefix.len()..]
            && let Some(end) = rest.find("</details>")
        {
            let ans = &rest[..end];
            if reveal {
                out.push_str("   [Revealed Answer] ");
                out.push_str(ans.trim());
            } else {
                out.push_str("   [Hidden Answer - press Space to reveal]");
            }
            out.push('\n');
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// RAII terminal guard that always restores raw mode, alternate screen, and cursor on drop.
struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = crossterm::terminal::disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = crossterm::execute!(
            stdout,
            crossterm::terminal::LeaveAlternateScreen,
            crossterm::cursor::Show
        );
    }
}

/// Runs the interactive terminal UI until the user quits (`q`, `Esc`, or `Ctrl+C`).
///
/// # Errors
///
/// Returns [`io::Error`] if terminal setup, drawing, or input polling fails.
pub fn run_tui(data_dir: &DataDir) -> io::Result<()> {
    use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
    use crossterm::execute;
    use crossterm::terminal::{EnterAlternateScreen, enable_raw_mode};
    use ratatui::Terminal;
    use ratatui::backend::CrosstermBackend;

    enable_raw_mode()?;
    let _guard = TerminalGuard;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut app = TuiApp::load(data_dir);
    loop {
        app.buddy_tick = app.buddy_tick.wrapping_add(1);
        terminal.draw(|f| app.render(f))?;
        if event::poll(Duration::from_millis(100))?
            && let Event::Key(key) = event::read()?
        {
            // Ignore KeyEventKind::Release and Repeat so Windows terminals never double-fire keys.
            if key.kind != KeyEventKind::Press {
                continue;
            }
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                return Ok(());
            }
            let quit = match key.code {
                KeyCode::Char('r' | 'R') if !app.tutor_input_mode => {
                    app.reload(data_dir);
                    false
                }
                KeyCode::Char(c) => {
                    let was_typing = app.tutor_input_mode;
                    let should_quit = app.handle_key(c);
                    if !was_typing && matches!(c, 't' | 'T' | 'm' | 'b' | 'B') {
                        app.save_prefs(data_dir);
                    }
                    should_quit
                }
                KeyCode::Enter if app.tutor_input_mode => {
                    app.submit_tutor_input();
                    false
                }
                KeyCode::Backspace if app.tutor_input_mode => {
                    app.backspace_tutor_input();
                    false
                }
                KeyCode::Esc if app.tutor_input_mode => {
                    app.cancel_tutor_input();
                    false
                }
                KeyCode::Tab => app.handle_key('\t'),
                KeyCode::Down => app.handle_key('j'),
                KeyCode::Up => app.handle_key('k'),
                KeyCode::Esc => true,
                _ => false,
            };
            if quit {
                return Ok(());
            }
        }
    }
}

fn format_dashboard_job_detail(job: &JobSummary) -> String {
    let mut extra = String::new();
    if !job.course_bind_line.is_empty() {
        extra.push('\n');
        extra.push_str(&job.course_bind_line);
    }
    if !job.citation_support_line.is_empty() {
        extra.push_str("\nCitation support: ");
        extra.push_str(&job.citation_support_line);
    }
    if !job.claim_check_line.is_empty() {
        extra.push_str("\nClaim check sheet: ");
        extra.push_str(&job.claim_check_line);
    }
    if !job.harness_session_line.is_empty() {
        extra.push_str("\nA+ harness: ");
        extra.push_str(&job.harness_session_line);
    }
    if !job.coherence_line.is_empty() {
        extra.push_str("\nCoherence: ");
        extra.push_str(&job.coherence_line);
    }
    if !job.conflict_resolution_line.is_empty() {
        extra.push_str("\nConflict resolution: ");
        extra.push_str(&job.conflict_resolution_line);
    }
    if job.has_citation_exports {
        extra.push_str("\nCitation exports: references.bib / references.csl.json");
    }
    if !job.echo_warnings_line.is_empty() {
        extra.push_str("\nSource independence: ");
        extra.push_str(&job.echo_warnings_line);
    }
    if !job.nemalo_evidence_line.is_empty() {
        extra.push_str("\nNemalo evidence: ");
        extra.push_str(&job.nemalo_evidence_line);
    }
    if !job.adaptive_status_line.is_empty() {
        extra.push('\n');
        extra.push_str(&job.adaptive_status_line);
    }
    // The list opens the handoff. Show it above everything else instead of halfway down.
    let mut first = String::new();
    let mut handoff = job.handoff.clone();
    if !job.check_first.is_empty() {
        first.push_str("\n\nCheck these first:");
        for line in &job.check_first {
            first.push_str("\n- ");
            first.push_str(line);
        }
        first.push('\n');
        if let Some(from) = handoff.find("## Check these first")
            && let Some(len) = handoff[from..].find("\n## About this draft")
        {
            handoff.replace_range(from..=from + len, "");
        }
    }
    format!(
        "Title: {}{first}\nProfile: {}\n{}\n{}\nPipeline progress: {}/9 stages complete{extra}\n\n--- Handoff Summary ---\n{}",
        job.title,
        job.profile_badge,
        job.effective_level_detail,
        job.route_context_summary,
        job.completed_stages,
        handoff
    )
}
