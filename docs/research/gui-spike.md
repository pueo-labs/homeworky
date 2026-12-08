# Wave 10 Native GUI Toolkit Spike: Slint vs Iced

Before implementing `crates/homeworky-gui`, we evaluated the two leading pure-Rust native GUI toolkits (zero Electron, zero Chromium, zero webview) as of December 2026: **Slint `1.19.1`** (first pick) and **Iced `0.14.0`** (runner-up).

## Evaluation Matrix

| Criterion | Slint `1.19.1` (Selected) | Iced `0.14.0` (Runner-up) |
| :--- | :--- | :--- |
| Native rendering (no webview/Electron) | Pure Rust `winit` + `femtovg` OpenGL + pure-Rust `renderer-software` fallback (no Qt, no C++ Skia needed) | Pure Rust `wgpu` + `tiny-skia` software renderer |
| Accessibility (`AccessKit`) | Built-in `accessibility` feature (`accesskit 0.25` + `accesskit_winit 0.34`), exposing native roles/labels to NVDA (Windows), VoiceOver (macOS), and Orca (Linux) out of the box | Partial / evolving ecosystem support; requires custom accessibility plumbing for full widget coverage |
| IME & International Text | Handled via `winit` + `parley` / `harfrust` text shaping across Latin, CJK, and accented European locales | Handled via `winit` + `cosmic-text` |
| Typography | System fonts via `fontdb` / `fontique` (zero bundled third-party font licensing burden) | System fonts via `cosmic-text` |
| Headless CI & Screenshot Testing | First-class `MinimalSoftwareWindow` software renderer runs headlessly on Linux CI (`gui_smoke.rs`) and renders exact pixel-for-pixel 1280x800 PNGs | Requires display/headless GPU setup or manual pixel harness |
| License | `GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0` (Royalty-free 2.0 satisfied via the built-in `AboutSlint` widget in Tab 5: Routes & About) | `MIT` (zero attribution UI requirement) |
| Core Engine Isolation | Lives strictly in workspace member `crates/homeworky-gui`; root `homeworky` crate remains 0 external dependencies | Same workspace isolation |

## Decision

We selected **Slint `1.19.1`** with `default-features = false` and `features = ["std", "backend-winit", "renderer-femtovg", "renderer-software", "accessibility", "compat-1-2"]` for `crates/homeworky-gui`:
1. **Accessibility first**: Built-in `AccessKit` support (`accesskit 0.25` + `accesskit_winit 0.34`) meets our keyboard-first and screen-reader bar across Windows, macOS, and Linux without custom FFI.
2. **Pure Rust builds on headless Linux CI**: Disabling `backend-qt` and `renderer-skia` avoids C++/Qt/Skia build toolchains completely while delivering fast native OpenGL (`femtovg`) and CPU software rendering fallback.
3. **Royalty-Free 2.0 attribution**: Included transparently via Slint's built-in `AboutSlint` component on the `Routes & About` view; if a downstream fork prefers MIT-only licensing without attribution UI, `crates/homeworky-gui` can be swapped for an `iced 0.14` frontend without touching a single line of the zero-dependency `homeworky` engine.
4. **Typography choice**: Uses OS system fonts discovered at runtime (`fontdb`/`fontique`), avoiding bundled font license debt while preserving native readability across Windows, macOS, and Linux.
