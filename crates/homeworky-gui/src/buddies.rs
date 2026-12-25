//! Native pixel-art Study Buddy sprite atlas loader, integer nearest-neighbor scaler, and
//! deterministic presentation-only pose state machine (Issue #49).
//!
//! Design invariants:
//! - Strictly presentation-only: animation ticks and one-shot transitions never mutate job
//!   state, pipeline stages, or tutor memory.
//! - Zero external runtime dependencies or network calls: four compact original `288 x 32`
//!   transparent PNG atlases are embedded via `include_bytes!` and decoded via `png`.
//! - Crisp pixel-art rendering: every `32 x 32` frame is integer-scaled (nearest-neighbor)
//!   into an RGBA8 buffer before wrapping in `slint::Image`, avoiding blurry interpolation at
//!   both 1x and `HiDPI` display scales.
//! - Safe fallback: if an atlas fails to decode, callers receive `None` and display an
//!   accessible text/monogram state cleanly without panicking.
//! - Zero idle CPU when `StudyBuddy::Off` or `reduced_motion == true`: `should_run_timer()`
//!   returns `false` so the Slint timer stops completely.

use std::collections::HashMap;
use std::io::Cursor;

use homeworky::fun::{BuddyMood, StudyBuddy};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Native logical pixel width/height of a single atlas frame.
pub const FRAME_SIZE: u32 = 32;
/// Number of horizontal pose frames stored in each `288 x 32` atlas.
pub const FRAME_COUNT: usize = 9;
/// Default integer nearest-neighbor scale factor (`32 * 3 = 96px` pixel-sharp output).
pub const DEFAULT_PIXEL_SCALE: u32 = 3;

const PIP_ATLAS_PNG: &[u8] = include_bytes!("../assets/buddies/pip.png");
const BYTE_ATLAS_PNG: &[u8] = include_bytes!("../assets/buddies/byte.png");
const NIBBLE_ATLAS_PNG: &[u8] = include_bytes!("../assets/buddies/nibble.png");
const KITSUNE_ATLAS_PNG: &[u8] = include_bytes!("../assets/buddies/kitsune.png");

/// Discrete expressive pose index in each `288 x 32` Study Buddy sprite atlas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuddyPose {
    /// Calm upright resting posture (frame 0).
    Idle = 0,
    /// Brief natural blink during `Idle` (frame 1).
    Blink = 1,
    /// Active pipeline working posture A (frame 2).
    WorkingA = 2,
    /// Active pipeline working posture B (frame 3).
    WorkingB = 3,
    /// Thoughtful posture when open questions await an answer (frame 4).
    Thoughtful = 4,
    /// Brief one-shot proud nod when a deliverable saves (frame 5; never implies QA/grade).
    SavedNod = 5,
    /// Calm matter-of-fact notice when a refusal or error needs review (frame 6).
    Attention = 6,
    /// Friendly one-shot wave on user click or picker preview (frame 7).
    Wave = 7,
    /// Subtle planted-feet breathing dip during calm `Idle` (frame 8, disabled in Reduced Motion).
    IdleBreathe = 8,
}

impl BuddyPose {
    /// 0-based horizontal frame index inside the `288 x 32` sprite atlas.
    #[must_use]
    pub const fn frame_index(self) -> usize {
        self as usize
    }

    /// Maps a picker preview pose index (`0=Idle, 1=Working, 2=Question, 3=Saved, 4=Notice, 5=Wave`).
    #[must_use]
    pub const fn from_preview_index(idx: i32) -> Self {
        match idx {
            1 => Self::WorkingA,
            2 => Self::Thoughtful,
            3 => Self::SavedNod,
            4 => Self::Attention,
            5 => Self::Wave,
            _ => Self::Idle,
        }
    }

    /// Plain-language pose label for accessibility and diagnostics (never color-only).
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Idle | Self::IdleBreathe | Self::Blink => "ready",
            Self::WorkingA | Self::WorkingB => "working",
            Self::Thoughtful => "waiting on question",
            Self::SavedNod => "draft saved",
            Self::Attention => "needs review",
            Self::Wave => "saying hi",
        }
    }
}

/// One-shot animation overlay that automatically expires back to the base workspace mood.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OneShot {
    pose: BuddyPose,
    remaining_ticks: u8,
}

/// Deterministic, presentation-only state machine for the optional Study Buddy character.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuddyController {
    buddy: StudyBuddy,
    mood: BuddyMood,
    reduced_motion: bool,
    tick: u32,
    one_shot: Option<OneShot>,
}

impl Default for BuddyController {
    fn default() -> Self {
        Self::new(StudyBuddy::Off, false)
    }
}

impl BuddyController {
    /// Creates a new controller initialized to `BuddyMood::Idle`.
    #[must_use]
    pub const fn new(buddy: StudyBuddy, reduced_motion: bool) -> Self {
        Self {
            buddy,
            mood: BuddyMood::Idle,
            reduced_motion,
            tick: 0,
            one_shot: None,
        }
    }

    /// Returns the currently selected Study Buddy.
    #[must_use]
    pub const fn buddy(&self) -> StudyBuddy {
        self.buddy
    }

    /// Returns the current authoritative workspace mood.
    #[must_use]
    pub const fn mood(&self) -> BuddyMood {
        self.mood
    }

    /// Returns whether reduced motion is enabled.
    #[must_use]
    pub const fn reduced_motion(&self) -> bool {
        self.reduced_motion
    }

    /// Returns the current deterministic UI clock tick.
    #[must_use]
    pub const fn tick(&self) -> u32 {
        self.tick
    }

    /// Whether the Slint animation timer should be running (`false` when `Off` or `reduced_motion`).
    #[must_use]
    pub const fn should_run_timer(&self) -> bool {
        !matches!(self.buddy, StudyBuddy::Off) && !self.reduced_motion
    }

    /// Updates the selected Study Buddy (`Off` clears any pending one-shot and stops animation).
    pub const fn set_buddy(&mut self, buddy: StudyBuddy) {
        self.buddy = buddy;
        if matches!(buddy, StudyBuddy::Off) {
            self.one_shot = None;
            self.tick = 0;
        }
    }

    /// Updates reduced motion (`true` clears any one-shot timer and stops periodic repaints).
    pub const fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        if reduced {
            self.one_shot = None;
        }
    }

    /// Updates the authoritative workspace mood; triggers a brief `SavedNod` one-shot when
    /// transitioning into `BuddyMood::Delivered` from `Cooking` or `Idle`.
    pub fn set_mood(&mut self, next: BuddyMood) {
        let prev = self.mood;
        self.mood = next;
        if next == BuddyMood::Delivered && prev != BuddyMood::Delivered && !self.reduced_motion {
            self.trigger_saved_nod();
        } else if next != BuddyMood::Delivered
            && self
                .one_shot
                .is_some_and(|os| os.pose == BuddyPose::SavedNod)
        {
            self.one_shot = None;
        }
    }

    /// Triggers a brief one-shot nod (4 ticks = ~1s) after a draft is saved, returning to idle.
    pub const fn trigger_saved_nod(&mut self) {
        if !matches!(self.buddy, StudyBuddy::Off) && !self.reduced_motion {
            self.one_shot = Some(OneShot {
                pose: BuddyPose::SavedNod,
                remaining_ticks: 4,
            });
        }
    }

    /// Triggers a brief friendly wave (3 ticks = ~0.75s) when the user clicks or previews a buddy.
    pub const fn trigger_wave(&mut self) {
        if !matches!(self.buddy, StudyBuddy::Off) && !self.reduced_motion {
            self.one_shot = Some(OneShot {
                pose: BuddyPose::Wave,
                remaining_ticks: 3,
            });
        }
    }

    /// Advances the presentation clock by one tick (`~250ms`), expiring one-shot animations back
    /// to the base mood pose. No-op when `Off` or `reduced_motion == true`.
    pub const fn advance_tick(&mut self) {
        if !self.should_run_timer() {
            return;
        }
        self.tick = self.tick.wrapping_add(1);
        if let Some(mut os) = self.one_shot {
            if os.remaining_ticks <= 1 {
                self.one_shot = None;
            } else {
                os.remaining_ticks -= 1;
                self.one_shot = Some(os);
            }
        }
    }

    /// Computes the active [`BuddyPose`] for the current mood, one-shot overlay, and UI clock.
    #[must_use]
    pub const fn active_pose(&self) -> BuddyPose {
        if self.reduced_motion {
            return match self.mood {
                BuddyMood::Idle => BuddyPose::Idle,
                BuddyMood::Cooking => BuddyPose::WorkingA,
                BuddyMood::WaitingOnQuestion => BuddyPose::Thoughtful,
                BuddyMood::Delivered => BuddyPose::SavedNod,
                BuddyMood::NeedsAttention => BuddyPose::Attention,
            };
        }
        if let Some(os) = self.one_shot {
            return os.pose;
        }
        match self.mood {
            BuddyMood::Idle | BuddyMood::Delivered => {
                // Natural calm blink once every 16 ticks (~4s), plus subtle 1px planted-feet
                // breathing dip for 4 ticks every cycle (ticks 6..10).
                let phase = self.tick % 16;
                if phase == 15 {
                    BuddyPose::Blink
                } else if matches!(phase, 6..=9) {
                    BuddyPose::IdleBreathe
                } else {
                    BuddyPose::Idle
                }
            }
            BuddyMood::Cooking => {
                // Deliberate working cadence alternating every 2 ticks (~500ms).
                if (self.tick / 2).is_multiple_of(2) {
                    BuddyPose::WorkingA
                } else {
                    BuddyPose::WorkingB
                }
            }
            BuddyMood::WaitingOnQuestion => BuddyPose::Thoughtful,
            BuddyMood::NeedsAttention => BuddyPose::Attention,
        }
    }

    /// Plain-language status text shown beside the buddy (always authoritative, never color-only).
    #[must_use]
    pub const fn status_badge(&self) -> &'static str {
        match self.mood {
            BuddyMood::Idle => "Ready",
            BuddyMood::Cooking => "Working",
            BuddyMood::WaitingOnQuestion => "Open question",
            BuddyMood::Delivered => "Draft saved",
            BuddyMood::NeedsAttention => "Needs review",
        }
    }

    /// Accessible description for screen readers combining character, state, and motion setting.
    #[must_use]
    pub fn accessible_label(&self) -> String {
        let motion = if self.reduced_motion {
            "static reduced motion"
        } else {
            self.active_pose().label()
        };
        format!(
            "Study buddy {} ({}, {})",
            self.buddy.display_name(),
            self.status_badge(),
            motion
        )
    }
}

/// Decoded RGBA8 pixel buffer for one upscaled buddy sprite frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedSpriteFrame {
    /// Upscaled image width in pixels.
    pub width: u32,
    /// Upscaled image height in pixels.
    pub height: u32,
    /// Tightly packed RGBA8 pixel bytes (`width * height * 4`).
    pub rgba: Vec<u8>,
}

/// Returns the embedded transparent PNG atlas bytes for `buddy`, or `None` for `Off`.
#[must_use]
pub const fn embedded_atlas_bytes(buddy: StudyBuddy) -> Option<&'static [u8]> {
    match buddy {
        StudyBuddy::Off => None,
        StudyBuddy::Pip => Some(PIP_ATLAS_PNG),
        StudyBuddy::Byte => Some(BYTE_ATLAS_PNG),
        StudyBuddy::Nibble => Some(NIBBLE_ATLAS_PNG),
        StudyBuddy::Kitsune => Some(KITSUNE_ATLAS_PNG),
    }
}

/// Decodes a `288 x 32` RGBA PNG atlas and extracts frame `frame_idx` (`0..9`) upscaled via
/// exact integer nearest-neighbor scaling (`scale >= 1`). Returns `None` cleanly on corrupt
/// bytes or unexpected dimensions so callers can fall back safely without panicking.
#[must_use]
pub fn decode_atlas_frame_rgba(
    png_bytes: &[u8],
    frame_idx: usize,
    scale: u32,
) -> Option<DecodedSpriteFrame> {
    if frame_idx >= FRAME_COUNT || scale == 0 || scale > 8 {
        return None;
    }
    let decoder = png::Decoder::new(Cursor::new(png_bytes));
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    let expected_w = FRAME_SIZE * u32::try_from(FRAME_COUNT).ok()?;
    if info.width != expected_w || info.height != FRAME_SIZE {
        return None;
    }
    let atlas_w = info.width as usize;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let frame_info = reader.next_frame(&mut buf).ok()?;
    let src = &buf[..frame_info.buffer_size()];
    let bpp = match frame_info.color_type {
        png::ColorType::Rgba => 4usize,
        png::ColorType::Rgb => 3usize,
        _ => return None,
    };

    let fw = FRAME_SIZE as usize;
    let fh = FRAME_SIZE as usize;
    let factor = scale as usize;
    let out_w = fw.checked_mul(factor)?;
    let out_h = fh.checked_mul(factor)?;
    let total_bytes = out_w.checked_mul(out_h)?.checked_mul(4)?;
    let mut rgba = vec![0u8; total_bytes];
    let src_x0 = frame_idx * fw;

    for y in 0..fh {
        for x in 0..fw {
            let si = (y * atlas_w + src_x0 + x) * bpp;
            if si + bpp > src.len() {
                return None;
            }
            let red = src[si];
            let green = src[si + 1];
            let blue = src[si + 2];
            let alpha = if bpp == 4 { src[si + 3] } else { 255 };
            for dy in 0..factor {
                let oy = y * factor + dy;
                for dx in 0..factor {
                    let ox = x * factor + dx;
                    let di = (oy * out_w + ox) * 4;
                    rgba[di] = red;
                    rgba[di + 1] = green;
                    rgba[di + 2] = blue;
                    rgba[di + 3] = alpha;
                }
            }
        }
    }

    Some(DecodedSpriteFrame {
        width: FRAME_SIZE * scale,
        height: FRAME_SIZE * scale,
        rgba,
    })
}

/// Cache of pre-scaled pixel-sharp `slint::Image` frames for all four Study Buddies.
#[derive(Default)]
pub struct BuddySpriteCache {
    frames: HashMap<(u8, usize), Image>,
}

impl BuddySpriteCache {
    /// Decodes and caches all four embedded Study Buddy atlases at `DEFAULT_PIXEL_SCALE`.
    /// Any individual frame that fails to decode is safely omitted so the UI falls back cleanly.
    #[must_use]
    pub fn load_embedded() -> Self {
        let mut cache = Self::default();
        for buddy in [
            StudyBuddy::Pip,
            StudyBuddy::Byte,
            StudyBuddy::Nibble,
            StudyBuddy::Kitsune,
        ] {
            if let Some(bytes) = embedded_atlas_bytes(buddy) {
                for pose_idx in 0..FRAME_COUNT {
                    if let Some(frame) =
                        decode_atlas_frame_rgba(bytes, pose_idx, DEFAULT_PIXEL_SCALE)
                    {
                        let pb = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                            &frame.rgba,
                            frame.width,
                            frame.height,
                        );
                        let key = (u8::try_from(buddy.index()).unwrap_or(0), pose_idx);
                        cache.frames.insert(key, Image::from_rgba8(pb));
                    }
                }
            }
        }
        cache
    }

    /// Returns the cached pixel-sharp `slint::Image` for `(buddy, pose)`, or `None` if unavailable.
    #[must_use]
    pub fn image_for(&self, buddy: StudyBuddy, pose: BuddyPose) -> Option<Image> {
        let key = (u8::try_from(buddy.index()).unwrap_or(0), pose.frame_index());
        self.frames.get(&key).cloned()
    }
}
