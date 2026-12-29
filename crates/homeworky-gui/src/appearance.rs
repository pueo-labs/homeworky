//! Appearance transition receipts and WCAG 2.1 AA (plus informational APCA)
//! reading-contrast qualification for `homeworky-gui` (Issue #57).
//!
//! All contrast calculations operate on compiled Slint sRGB tokens directly,
//! never hardcoded duplicates, and explicitly distinguish headless synthetic
//! qualification from native desktop session receipts.

use homeworky::json::{JsonNumber, JsonValue};
use slint::ComponentHandle;

use crate::{MainWindow, StudioTheme};

/// Minimum WCAG 2.1 AA contrast ratio for normal body text and small metadata.
pub const WCAG_AA_TEXT_MIN: f64 = 4.5;

/// Minimum WCAG 2.1 AA contrast ratio for large text and non-text UI focus cues.
pub const WCAG_AA_UI_MIN: f64 = 3.0;

/// Opaque sRGB color triple captured from compiled Slint theme tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SrgbColor {
    /// Red channel (`0..=255`).
    pub r: u8,
    /// Green channel (`0..=255`).
    pub g: u8,
    /// Blue channel (`0..=255`).
    pub b: u8,
    /// Alpha channel (`0..=255`, must be `255` for opaque contrast checks).
    pub a: u8,
}

impl SrgbColor {
    /// Constructs an opaque sRGB color from 8-bit channels.
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Formats the color as an uppercase `#RRGGBB` hex literal.
    #[must_use]
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// Computes WCAG 2.1 relative luminance (`0.0..=1.0`).
    #[must_use]
    pub fn relative_luminance(self) -> f64 {
        let linear = |channel: u8| {
            let x = f64::from(channel) / 255.0;
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }
}

impl From<slint::Color> for SrgbColor {
    fn from(color: slint::Color) -> Self {
        Self {
            r: color.red(),
            g: color.green(),
            b: color.blue(),
            a: color.alpha(),
        }
    }
}

/// Computes the WCAG 2.1 contrast ratio (`1.0..=21.0`) between two opaque sRGB colors.
#[must_use]
pub fn wcag_contrast_ratio(fg: SrgbColor, bg: SrgbColor) -> f64 {
    let l1 = fg.relative_luminance();
    let l2 = bg.relative_luminance();
    (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
}

/// Computes informational APCA W3 (`0.0.98G-4g`) lightness contrast `Lc` (`-108.0..=106.0`).
///
/// Normative pass/fail gates use WCAG 2.1 AA (`wcag_contrast_ratio`); `apca_lc` is
/// recorded alongside WCAG ratios for typography readability review.
#[must_use]
pub fn apca_lc(text: SrgbColor, bg: SrgbColor) -> f64 {
    let ys = |c: SrgbColor| {
        let lin = |v: u8| (f64::from(v) / 255.0).powf(2.4);
        let y = 0.212_672_9 * lin(c.r) + 0.715_152_2 * lin(c.g) + 0.072_175_0 * lin(c.b);
        if y < 0.022 {
            y + (0.022 - y).powf(1.414)
        } else {
            y
        }
    };
    let yt = ys(text);
    let yb = ys(bg);
    if (yb - yt).abs() < 0.0005 {
        return 0.0;
    }
    let raw = if yb > yt {
        (yb.powf(0.56) - yt.powf(0.57)) * 1.14
    } else {
        (yb.powf(0.65) - yt.powf(0.62)) * 1.14
    };
    if raw.abs() < 0.1 {
        0.0
    } else if raw > 0.0 {
        (raw - 0.027) * 100.0
    } else {
        (raw + 0.027) * 100.0
    }
}

/// Full compiled snapshot of `StudioTheme` surface and ink tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaletteSnapshot {
    /// Root window canvas background (`bg-root`).
    pub bg_root: SrgbColor,
    /// Left sidebar background (`bg-sidebar`).
    pub bg_sidebar: SrgbColor,
    /// Primary reading and card surface (`bg-surface`).
    pub bg_surface: SrgbColor,
    /// Subtle panel, code block, and button surface (`bg-subtle`).
    pub bg_subtle: SrgbColor,
    /// Hovered row or control background (`bg-hover`).
    pub bg_hover: SrgbColor,
    /// Selected sidebar row background (`bg-selected`).
    pub bg_selected: SrgbColor,
    /// Soft accent surface for cooking banner and text selection (`accent-soft`).
    pub accent_soft: SrgbColor,
    /// Primary filled button background (`accent-fill`).
    pub accent_fill: SrgbColor,
    /// Primary body text and headings (`fg-primary`).
    pub fg_primary: SrgbColor,
    /// Secondary headings, blockquotes, and header metadata (`fg-secondary`).
    pub fg_secondary: SrgbColor,
    /// Small metadata, timestamps, placeholders, and disabled labels (`fg-muted`).
    pub fg_muted: SrgbColor,
    /// Citation links and active focus outlines (`accent`).
    pub accent: SrgbColor,
    /// Foreground label on primary accent buttons (`accent-fg`).
    pub accent_fg: SrgbColor,
    /// Positive / grounded status indicator ink (`status-ok`).
    pub status_ok: SrgbColor,
    /// Warning / attention status indicator ink (`status-warn`).
    pub status_warn: SrgbColor,
}

impl PaletteSnapshot {
    /// Reads every opaque token directly from the compiled Slint `StudioTheme` global.
    #[must_use]
    pub fn from_studio_theme(theme: &StudioTheme<'_>) -> Self {
        Self {
            bg_root: theme.get_bg_root().into(),
            bg_sidebar: theme.get_bg_sidebar().into(),
            bg_surface: theme.get_bg_surface().into(),
            bg_subtle: theme.get_bg_subtle().into(),
            bg_hover: theme.get_bg_hover().into(),
            bg_selected: theme.get_bg_selected().into(),
            accent_soft: theme.get_accent_soft().into(),
            accent_fill: theme.get_accent_fill().into(),
            fg_primary: theme.get_fg_primary().into(),
            fg_secondary: theme.get_fg_secondary().into(),
            fg_muted: theme.get_fg_muted().into(),
            accent: theme.get_accent().into(),
            accent_fg: theme.get_accent_fg().into(),
            status_ok: theme.get_status_ok().into(),
            status_warn: theme.get_status_warn().into(),
        }
    }

    /// Captures a compiled snapshot after setting explicit `theme_mode` (`1`=Light, `2`=Dark)
    /// and `palette_mode` (`0`=Studio, `1`=Paper & Ink) on `MainWindow`.
    #[must_use]
    pub fn capture_from_window(win: &MainWindow, theme_mode: i32, palette_mode: i32) -> Self {
        win.set_theme_mode(theme_mode);
        win.set_palette_mode(palette_mode);
        let theme = win.global::<StudioTheme>();
        Self::from_studio_theme(&theme)
    }
}

/// Contrast check result for one concrete workspace UI or reading role.
#[derive(Clone, Debug, PartialEq)]
pub struct RoleContrastResult {
    /// Stable identifier matching the concrete `app.slint` / `markdown.slint` / `buddy.slint` role.
    pub role_id: String,
    /// Foreground color token value.
    pub fg: SrgbColor,
    /// Background color token value.
    pub bg: SrgbColor,
    /// Required WCAG 2.1 AA minimum ratio (`4.5` for text, `3.0` for UI focus/graphics).
    pub required_wcag: f64,
    /// Measured WCAG 2.1 contrast ratio.
    pub wcag_ratio: f64,
    /// Informational APCA `Lc` value.
    pub apca_lc: f64,
}

impl RoleContrastResult {
    /// Evaluates one role pair against `required_wcag` and requires opaque sRGB channels.
    #[must_use]
    pub fn evaluate(role_id: impl Into<String>, fg: SrgbColor, bg: SrgbColor, min: f64) -> Self {
        let wcag_ratio = wcag_contrast_ratio(fg, bg);
        let apca = apca_lc(fg, bg);
        Self {
            role_id: role_id.into(),
            fg,
            bg,
            required_wcag: min,
            wcag_ratio,
            apca_lc: apca,
        }
    }

    /// Returns `true` when both colors are opaque and meet `required_wcag`.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.fg.a == 255 && self.bg.a == 255 && self.wcag_ratio >= self.required_wcag
    }

    /// Serializes this role result to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("role_id".into(), JsonValue::string(&self.role_id)),
            ("fg".into(), JsonValue::string(self.fg.to_hex())),
            ("bg".into(), JsonValue::string(self.bg.to_hex())),
            (
                "required_wcag".into(),
                JsonValue::Number(JsonNumber::Float(round2(self.required_wcag))),
            ),
            (
                "wcag_ratio".into(),
                JsonValue::Number(JsonNumber::Float(round2(self.wcag_ratio))),
            ),
            (
                "apca_lc".into(),
                JsonValue::Number(JsonNumber::Float(round2(self.apca_lc))),
            ),
            ("passed".into(), JsonValue::Bool(self.passed())),
        ])
    }
}

/// Complete contrast qualification report for one compiled palette variant.
#[derive(Clone, Debug, PartialEq)]
pub struct ContrastAuditReport {
    /// Human-readable variant label (for example `Studio Light` or `Warm Paper`).
    pub palette_name: String,
    /// Concrete workspace role checks (`16` named roles mapped to Slint components).
    pub role_checks: Vec<RoleContrastResult>,
    /// Exhaustive `7 surfaces x 6 inks` cross-product checks (`42` pairs).
    pub matrix_checks: Vec<RoleContrastResult>,
}

impl ContrastAuditReport {
    /// Returns `true` when every explicit workspace role AND every matrix pair passes.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.role_checks.iter().all(RoleContrastResult::passed)
            && self.matrix_checks.iter().all(RoleContrastResult::passed)
    }

    /// Returns all failing role and matrix checks.
    #[must_use]
    pub fn failing_checks(&self) -> Vec<&RoleContrastResult> {
        self.role_checks
            .iter()
            .chain(self.matrix_checks.iter())
            .filter(|r| !r.passed())
            .collect()
    }

    /// Minimum WCAG ratio across all text checks (`required_wcag >= 4.5`).
    #[must_use]
    pub fn min_text_ratio(&self) -> f64 {
        self.role_checks
            .iter()
            .chain(self.matrix_checks.iter())
            .filter(|r| r.required_wcag >= WCAG_AA_TEXT_MIN)
            .map(|r| r.wcag_ratio)
            .fold(f64::INFINITY, f64::min)
    }

    /// Serializes the audit report to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("palette_name".into(), JsonValue::string(&self.palette_name)),
            ("passed".into(), JsonValue::Bool(self.passed())),
            (
                "min_text_ratio".into(),
                JsonValue::Number(JsonNumber::Float(round2(self.min_text_ratio()))),
            ),
            (
                "role_checks".into(),
                JsonValue::Array(
                    self.role_checks
                        .iter()
                        .map(RoleContrastResult::to_json)
                        .collect(),
                ),
            ),
            (
                "matrix_pair_count".into(),
                JsonValue::u64(self.matrix_checks.len() as u64),
            ),
            (
                "failing_count".into(),
                JsonValue::u64(self.failing_checks().len() as u64),
            ),
        ])
    }
}

/// Evaluates all 16 concrete study-workspace roles plus the full `7 x 6` surface/ink matrix.
#[must_use]
pub fn audit_palette_snapshot(
    palette_name: impl Into<String>,
    p: PaletteSnapshot,
) -> ContrastAuditReport {
    ContrastAuditReport {
        palette_name: palette_name.into(),
        role_checks: evaluate_workspace_roles(p),
        matrix_checks: evaluate_surface_ink_matrix(p),
    }
}

fn evaluate_workspace_roles(p: PaletteSnapshot) -> Vec<RoleContrastResult> {
    let mut roles = Vec::with_capacity(16);
    roles.extend(reading_surface_roles(p));
    roles.extend(control_and_status_roles(p));
    roles
}

fn reading_surface_roles(p: PaletteSnapshot) -> [RoleContrastResult; 8] {
    [
        RoleContrastResult::evaluate(
            "study_instructions_and_draft_body",
            p.fg_primary,
            p.bg_surface,
            WCAG_AA_TEXT_MIN,
        ),
        RoleContrastResult::evaluate(
            "secondary_headings_and_blockquotes",
            p.fg_secondary,
            p.bg_surface,
            WCAG_AA_TEXT_MIN,
        ),
        RoleContrastResult::evaluate(
            "citation_links_on_reading_surface",
            p.accent,
            p.bg_surface,
            WCAG_AA_TEXT_MIN,
        ),
        RoleContrastResult::evaluate(
            "subtle_draft_notice_on_reading_surface",
            p.fg_muted,
            p.bg_surface,
            WCAG_AA_TEXT_MIN,
        ),
        RoleContrastResult::evaluate(
            "code_block_on_subtle_surface",
            p.fg_primary,
            p.bg_subtle,
            WCAG_AA_TEXT_MIN,
        ),
        RoleContrastResult::evaluate(
            "header_meta_on_subtle_surface",
            p.fg_secondary,
            p.bg_subtle,
            WCAG_AA_TEXT_MIN,
        ),
        RoleContrastResult::evaluate(
            "small_metadata_on_selected_row",
            p.fg_muted,
            p.bg_selected,
            WCAG_AA_TEXT_MIN,
        ),
        RoleContrastResult::evaluate(
            "small_metadata_on_hover_row",
            p.fg_muted,
            p.bg_hover,
            WCAG_AA_TEXT_MIN,
        ),
    ]
}

fn control_and_status_roles(p: PaletteSnapshot) -> [RoleContrastResult; 8] {
    [
        RoleContrastResult::evaluate(
            "sidebar_metadata_on_sidebar",
            p.fg_muted,
            p.bg_sidebar,
            WCAG_AA_TEXT_MIN,
        ),
        RoleContrastResult::evaluate(
            "route_spend_focus_ring_on_input",
            p.accent,
            p.bg_root,
            WCAG_AA_UI_MIN,
        ),
        RoleContrastResult::evaluate(
            "warning_notice_on_subtle_panel",
            p.status_warn,
            p.bg_subtle,
            WCAG_AA_TEXT_MIN,
        ),
        RoleContrastResult::evaluate(
            "ok_status_on_subtle_panel",
            p.status_ok,
            p.bg_subtle,
            WCAG_AA_TEXT_MIN,
        ),
        RoleContrastResult::evaluate(
            "disabled_button_label_on_subtle_button",
            p.fg_muted,
            p.bg_subtle,
            WCAG_AA_TEXT_MIN,
        ),
        RoleContrastResult::evaluate(
            "primary_button_label_on_accent_fill",
            p.accent_fg,
            p.accent_fill,
            WCAG_AA_TEXT_MIN,
        ),
        RoleContrastResult::evaluate(
            "selection_highlight_text",
            p.fg_primary,
            p.accent_soft,
            WCAG_AA_TEXT_MIN,
        ),
        RoleContrastResult::evaluate(
            "buddy_cooking_badge_and_banner",
            p.accent,
            p.accent_soft,
            WCAG_AA_TEXT_MIN,
        ),
    ]
}

fn evaluate_surface_ink_matrix(p: PaletteSnapshot) -> Vec<RoleContrastResult> {
    let surfaces = [
        ("bg_root", p.bg_root),
        ("bg_sidebar", p.bg_sidebar),
        ("bg_surface", p.bg_surface),
        ("bg_subtle", p.bg_subtle),
        ("bg_hover", p.bg_hover),
        ("bg_selected", p.bg_selected),
        ("accent_soft", p.accent_soft),
    ];
    let inks = [
        ("fg_primary", p.fg_primary),
        ("fg_secondary", p.fg_secondary),
        ("fg_muted", p.fg_muted),
        ("accent", p.accent),
        ("status_ok", p.status_ok),
        ("status_warn", p.status_warn),
    ];

    let mut matrix_checks = Vec::with_capacity(surfaces.len() * inks.len());
    for (s_name, s_col) in surfaces {
        for (i_name, i_col) in inks {
            matrix_checks.push(RoleContrastResult::evaluate(
                format!("matrix:{i_name}_on_{s_name}"),
                i_col,
                s_col,
                WCAG_AA_TEXT_MIN,
            ));
        }
    }
    matrix_checks
}

/// Audits all four compiled Slint palettes (`Studio Light`, `Studio Dark`,
/// `Warm Paper`, and `Late-Night Ink`) on `win`.
#[must_use]
pub fn audit_all_compiled_palettes(win: &MainWindow) -> Vec<ContrastAuditReport> {
    let variants = [
        ("Studio Light", 1, 0),
        ("Studio Dark", 2, 0),
        ("Warm Paper", 1, 1),
        ("Late-Night Ink", 2, 1),
    ];
    variants
        .into_iter()
        .map(|(name, theme_mode, palette_mode)| {
            let snap = PaletteSnapshot::capture_from_window(win, theme_mode, palette_mode);
            audit_palette_snapshot(name, snap)
        })
        .collect()
}

/// Distinguishes synthetic headless qualification from live native desktop sessions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppearanceEvidenceKind {
    /// Automated headless Slint software-renderer verification (not a native OS session).
    SyntheticHeadlessSlint,
    /// Real interactive Windows, macOS, or Linux (Wayland/X11) desktop session.
    NativeDesktopSession,
}

impl AppearanceEvidenceKind {
    /// Returns the stable machine-readable schema identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SyntheticHeadlessSlint => "synthetic_headless_slint",
            Self::NativeDesktopSession => "native_desktop_session",
        }
    }
}

/// Outcome of one non-destructive workspace invariant check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvariantStatus {
    /// Observed state remained byte-for-byte intact across the transition.
    Preserved,
    /// Observed state changed unexpectedly across the transition.
    Changed,
}

impl InvariantStatus {
    /// Converts a boolean check outcome into an [`InvariantStatus`].
    #[must_use]
    pub const fn from_preserved(preserved: bool) -> Self {
        if preserved {
            Self::Preserved
        } else {
            Self::Changed
        }
    }

    /// Returns `true` when the invariant was preserved.
    #[must_use]
    pub const fn is_preserved(self) -> bool {
        matches!(self, Self::Preserved)
    }
}

/// Non-destructive state preservation record captured at one transition step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StateInvarianceFlags {
    /// Whether the active draft text and rendered Markdown blocks remained identical.
    pub draft: InvariantStatus,
    /// Whether spend caps and local endpoint settings remained identical.
    pub spend_caps: InvariantStatus,
    /// Whether Study Buddy pixel-art sprite bytes remained identical (zero tinting).
    pub buddy_pixels: InvariantStatus,
    /// Whether `config.json` remained unchanged during live OS appearance transitions.
    pub config: InvariantStatus,
}

impl StateInvarianceFlags {
    /// Returns `true` when every state invariant held at this step.
    #[must_use]
    pub const fn all_ok(self) -> bool {
        self.draft.is_preserved()
            && self.spend_caps.is_preserved()
            && self.buddy_pixels.is_preserved()
            && self.config.is_preserved()
    }
}

/// One observed step in a live appearance transition sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransitionStep {
    /// Short description of the transition step.
    pub step_label: String,
    /// Active theme preference (`0`=System, `1`=Light, `2`=Dark).
    pub preference: i32,
    /// Platform appearance input (`0`=Light, `1`=Dark, `-1`=Unknown/unavailable).
    pub system_mode: i32,
    /// Whether the `System (Dark fallback)` indicator was active.
    pub fallback_active: bool,
    /// Resolved rendering polarity (`0`=Light, `1`=Dark).
    pub resolved_mode: i32,
    /// Active reading palette (`0`=Studio, `1`=Paper & Ink).
    pub palette_mode: i32,
    /// Non-destructive state preservation invariants checked at this step.
    pub invariants: StateInvarianceFlags,
}

impl TransitionStep {
    /// Serializes this transition step to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("step_label".into(), JsonValue::string(&self.step_label)),
            (
                "preference".into(),
                JsonValue::i64(i64::from(self.preference)),
            ),
            (
                "system_mode".into(),
                JsonValue::i64(i64::from(self.system_mode)),
            ),
            (
                "fallback_active".into(),
                JsonValue::Bool(self.fallback_active),
            ),
            (
                "resolved_mode".into(),
                JsonValue::i64(i64::from(self.resolved_mode)),
            ),
            (
                "palette_mode".into(),
                JsonValue::i64(i64::from(self.palette_mode)),
            ),
            (
                "draft_preserved".into(),
                JsonValue::Bool(self.invariants.draft.is_preserved()),
            ),
            (
                "spend_caps_preserved".into(),
                JsonValue::Bool(self.invariants.spend_caps.is_preserved()),
            ),
            (
                "buddy_pixels_identical".into(),
                JsonValue::Bool(self.invariants.buddy_pixels.is_preserved()),
            ),
            (
                "config_unchanged".into(),
                JsonValue::Bool(self.invariants.config.is_preserved()),
            ),
            (
                "all_invariants_ok".into(),
                JsonValue::Bool(self.invariants.all_ok()),
            ),
        ])
    }
}

/// Structured receipt recording appearance transitions and compiled contrast audits.
#[derive(Clone, Debug, PartialEq)]
pub struct AppearanceTransitionReceipt {
    /// Honest evidence scope (`synthetic_headless_slint` or `native_desktop_session`).
    pub evidence_kind: AppearanceEvidenceKind,
    /// Target OS identifier (for example `windows`, `macos`, `linux`).
    pub os: String,
    /// Windowing session kind (for example `headless-software`, `wayland`, `x11`).
    pub session_type: String,
    /// Display scale percentage verified (`100`, `125`, `150`, `175`, or `200`).
    pub scale_percent: u16,
    /// Ordered appearance transition steps recorded on a single open window.
    pub steps: Vec<TransitionStep>,
    /// Compiled contrast audit reports attached to this receipt.
    pub contrast_audits: Vec<ContrastAuditReport>,
}

impl AppearanceTransitionReceipt {
    /// Returns `true` when every transition step preserved all invariants and every audit passed.
    #[must_use]
    pub fn passed(&self) -> bool {
        !self.steps.is_empty()
            && self.steps.iter().all(|s| s.invariants.all_ok())
            && !self.contrast_audits.is_empty()
            && self.contrast_audits.iter().all(ContrastAuditReport::passed)
    }

    /// Serializes the full receipt to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            (
                "schema".into(),
                JsonValue::string("homeworky.appearance-receipt.v1"),
            ),
            (
                "evidence_kind".into(),
                JsonValue::string(self.evidence_kind.as_str()),
            ),
            ("os".into(), JsonValue::string(&self.os)),
            ("session_type".into(), JsonValue::string(&self.session_type)),
            (
                "scale_percent".into(),
                JsonValue::u64(u64::from(self.scale_percent)),
            ),
            ("passed".into(), JsonValue::Bool(self.passed())),
            (
                "steps".into(),
                JsonValue::Array(self.steps.iter().map(TransitionStep::to_json).collect()),
            ),
            (
                "contrast_audits".into(),
                JsonValue::Array(
                    self.contrast_audits
                        .iter()
                        .map(ContrastAuditReport::to_json)
                        .collect(),
                ),
            ),
        ])
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}
