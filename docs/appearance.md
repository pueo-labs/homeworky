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

## Contrast checks

The [headless tests](../crates/homeworky-gui/tests/gui_callbacks.rs)
read compiled Slint colors. They require at least 4.5 to 1 for text,
including larger type, and 3 to 1 for input focus against its field.
These are opaque foreground and background ratios before antialiasing.

| Workspace role | Light | Dark |
| --- | ---: | ---: |
| Study instructions and draft body on the reading surface | 17.72 | 14.84 |
| Secondary text on that surface | 7.05 | 6.30 |
| Citation link on that surface | 7.44 | 7.76 |
| Small metadata on a selected row | 4.88 | 4.80 |
| Route and spend field focus against the input | 6.87 | 8.44 |
| Warning on a subtle panel | 6.28 | 6.65 |
| Disabled label on a subtle button | 5.60 | 5.26 |
| White label on the primary button | 5.85 | 4.98 |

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
while the same window stays open. To qualify a desktop, record the OS and
version, session type (including Wayland or X11), scale and portal availability.
Use a synthetic draft. With System selected, change desktop appearance in
both directions without reopening the app. Verify the draft, focus, spend
limits and buddy stay intact. Repeat with a fixed choice and restart, then
return to System. Record the selected option and observed palette for each
step. Include a missing-portal session to exercise the fallback.
