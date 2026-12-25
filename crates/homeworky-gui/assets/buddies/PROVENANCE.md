# Study Buddy Pixel-Art Assets Provenance

All four Study Buddy sprite atlases in this directory are original artwork created specifically for `homeworky` and distributed under the repository's Apache-2.0 license (zero third-party or externally licensed assets, zero network dependencies).

## Files and Layout

| File | Character | Personality & Prop | Atlas Size | Frame Size |
| --- | --- | --- | --- | --- |
| `pip.png` | Pip | Spectacled owl strategist with open study book | `288 x 32` RGBA PNG | 9 frames of `32 x 32` |
| `byte.png` | Byte | Cream & slate CRT bot inspecting paper | `288 x 32` RGBA PNG | 9 frames of `32 x 32` |
| `nibble.png` | Nibble | Tuxedo focus cat with blue study notebook & pencil | `288 x 32` RGBA PNG | 9 frames of `32 x 32` |
| `kitsune.png` | Kitsune | Terracotta citation fox with brass magnifying glass | `288 x 32` RGBA PNG | 9 frames of `32 x 32` |

## Frame Strip Contract (`y = 30` Fixed Foot Baseline)

| Frame Index | Pose | Trigger |
| --- | --- | --- |
| `0` | `Idle` | Default resting posture |
| `1` | `Blink` | Brief timed blink during `Idle` (disabled in Reduced Motion) |
| `2` | `WorkingA` | Active pipeline drafting / checking (alternates with `WorkingB`) |
| `3` | `WorkingB` | Active pipeline drafting / checking second frame |
| `4` | `Thoughtful` | Job has unanswered open question(s) in `questions.json` |
| `5` | `SavedNod` | Brief one-shot nod when a deliverable saves (auto-returns to `Idle`; never implies grade or QA pass) |
| `6` | `Attention` | Calm matter-of-fact notice when a refusal or error requires review |
| `7` | `Wave` | Brief one-shot friendly wave on user click or picker preview |
| `8` | `IdleBreathe` | Subtle 1px planted-feet breathing dip during calm `Idle` (disabled in Reduced Motion) |

## Quiet Study Workspace Rules

- Strictly optional (`Off` by default) and presentation-only; animation ticks never mutate job state, pipeline stages, or tutor memory.
- Integer nearest-neighbor scaling in Rust (`crates/homeworky-gui/src/buddies.rs`) keeps every pixel sharp at 1x and HiDPI scales.
- Reduced Motion stops the animation timer completely and renders a static, equally informative pose alongside authoritative text status.
