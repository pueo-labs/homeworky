# Appearance and readability

Choose **System** to follow live desktop appearance. **Light** and **Dark**
stay fixed until you change them, including after a restart. Switching back
to System uses the latest reported appearance. Appearance updates never
write your preference, change the draft or recolor Study Buddy pixels.

The [studio palette](../crates/homeworky-gui/ui/theme.slint) binds to
Slint's color scheme. This uses the existing window backend on Windows
and macOS and the desktop settings portal on Linux. Homeworky does not
poll or launch a settings command on the UI thread. If the backend reports
no scheme, the selected control reads **System (Dark fallback)**. Pick an
explicit palette if the desktop or portal does not send changes.

## Optional Paper & Ink reading palette

Alongside the default **Studio** palette, the header includes an opt-in
**Paper & Ink** reading palette (`ui_palette = "paper-ink"` in `config.json`).
It pairs **Warm Paper** (`#FCF9F2` reading surface with deep iron-gall ink
`#1F1D1A`) when Light is active and **Late-Night Ink** (`#1B1F2A` slate-ink
surface with `#EFECE4` parchment ink) when Dark is active.

- Clicking **Paper & Ink** previews the palette live without writing
  `config.json`.
- Click **Save** to persist the preference across restarts, **Cancel** to
  discard an unsaved preview, or **Reset** to return to **Studio**.
- Switching palettes never tints source documents, Study Buddy pixel-art
  sprites, accessibility markers, or authored deliverables.

## Contrast checks

The [appearance audit module](../crates/homeworky-gui/src/appearance.rs) and
[headless contrast tests](../crates/homeworky-gui/tests/appearance_and_contrast.rs)
read compiled Slint colors directly across all 16 concrete workspace roles
plus the full `7 x 6` surface/ink matrix. They enforce at least 4.5 to 1
(WCAG 2.1 AA) for normal text, small metadata, and disabled button labels,
and at least 3 to 1 for input focus outlines (with informational APCA `Lc`
recorded alongside WCAG ratios). Planted negative controls confirm that
historical low-contrast tokens (`#878790` on `#F6F6F4` at 3.29:1 and
`#6C6C76` on `#1A1A1E` at 3.34:1) and mutated low-contrast roles fail closed.
These are opaque sRGB foreground and background ratios before antialiasing.

| Workspace role | Studio Light | Studio Dark | Warm Paper | Late-Night Ink |
| --- | ---: | ---: | ---: | ---: |
| Study instructions and draft body on the reading surface | 17.72 | 14.84 | 15.99 | 13.94 |
| Secondary text on that surface | 7.05 | 6.30 | 8.10 | 7.26 |
| Citation link on that surface | 7.44 | 7.76 | 8.41 | 8.11 |
| Small metadata on a selected row | 4.88 | 4.80 | 5.85 | 5.12 |
| Route and spend field focus against the input | 6.87 | 8.44 | 7.99 | 9.07 |
| Warning on a subtle panel | 6.28 | 6.65 | 6.73 | 7.22 |
| Disabled label on a subtle button | 5.60 | 5.26 | 6.83 | 5.98 |
| White label on the primary button | 5.85 | 4.98 | 7.07 | 5.72 |

Labels accompany status dots. Focused text fields gain a thicker outline.
Disabled buttons expose their state to accessibility tools and use a
muted label on a neutral surface without fading the whole control.

## Scaled examples

The Windows software renderer drew the synthetic workspace at 1280 by
800 logical pixels. Open the [Routes view at 125%](screenshots/routes-125.png)
to inspect spend fields, status labels and small metadata at 1600 by 1000.
The [Study Guide at 200%](screenshots/study-guide-200.png) shows instructions,
a citation and the optional buddy at 2560 by 1600. The renderer draws at
each scale directly. These are synthetic examples, with no real assignments.

    cargo run --locked -p homeworky-gui --example render_screenshots -- target/appearance-125 125
    cargo run --locked -p homeworky-gui --example render_screenshots -- target/appearance-200 200

The optional second argument accepts 100, 125, 150, 175 or 200. Omit it
to render the [standard gallery](screenshots.md).

## Native checks still needed

The synthetic tests inject Light, Dark and unknown values into the studio
while the same window stays open and emit a structured
`homeworky.appearance-receipt.v1` JSON receipt marked
`evidence_kind: "synthetic_headless_slint"`. Automated checks do not prove
OS portal delivery. To qualify a real desktop session, record the OS and
version, session type (including Wayland or X11), scale and portal
availability. Use a synthetic draft. With System selected, change desktop
appearance in both directions without reopening the app. Verify the draft,
focus, spend limits and buddy stay intact. Repeat with a fixed choice and
restart, then return to System. Record the selected option and observed
palette for each step. Include a missing-portal session to exercise the
fallback.

## Native check on Wayland (January 1, 2027)

| Item | Recorded |
| --- | --- |
| Build | Published `v0.19.0` Linux x64 download, checksum matched |
| Desktop | Arch-based Linux, kernel 7.3.10, Hyprland 0.57.2, Wayland, scale 2 |
| Portal | `xdg-desktop-portal` 1.22.1 with the GTK backend 1.15.3 |
| Option | System selected, one window left open throughout |

The desktop setting went light, dark, light, dark. After each change the
portal reported the new value, and a screenshot two seconds later showed
the matching Studio palette. The sidebar measured `#EEEEEB` in both light
steps and `#161619` in both dark steps. The draft file was unchanged.

The check ran in a private settings session on a virtual monitor. It did
not cover a fixed choice across a restart, a missing portal, keyboard
focus or spend limits in a live window. GNOME, KDE, X11, Windows and
macOS still need their own sessions.

The same session showed a layout limit. A tiling desktop can make the
window narrower than its 980 pixel minimum, and then the toolbar and the
draft are cut off at the right edge
([#77](https://github.com/pueo-labs/homeworky/issues/77)).
