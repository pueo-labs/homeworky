//! Export, with a look at a filled PDF worksheet before it is saved.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use homeworky_docs::pdf_form::{PdfFillReport, WorksheetDraft};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};

use crate::slint_ui::SheetPlacementRow;
use crate::workspace::{
    Export, GuiJob, open_file_in_os, save_worksheet, start_export, write_worksheet_preview,
};
use crate::{GuiState, MainWindow, lock_state};

/// The worksheet being looked over, if any.
type Open = Arc<Mutex<Option<(GuiJob, WorksheetDraft)>>>;

fn held(open: &Open) -> MutexGuard<'_, Option<(GuiJob, WorksheetDraft)>> {
    open.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs exports and worksheet changes one at a time, away from the window's thread.
#[derive(Clone)]
struct Runner {
    window: Weak<MainWindow>,
    busy: Arc<AtomicBool>,
}

impl Runner {
    fn say(&self, text: &str) {
        if let Some(win) = self.window.upgrade() {
            win.set_status_message(SharedString::from(text));
        }
    }

    /// Says what it is `doing`, does `work` in the background and hands its result to `done` in the window.
    fn run<T: Send + 'static>(
        &self,
        doing: &str,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&MainWindow, T) + Send + 'static,
    ) {
        struct ResetFlag(Arc<AtomicBool>);
        impl Drop for ResetFlag {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        if self.busy.swap(true, Ordering::AcqRel) {
            self.say("An export is already running.");
            return;
        }
        if let Some(win) = self.window.upgrade() {
            win.set_status_message(SharedString::from(doing));
            win.set_sheet_review_busy(true);
        }
        let window = self.window.clone();
        let reset = ResetFlag(Arc::clone(&self.busy));
        std::thread::spawn(move || {
            let result = work();
            drop(reset);
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(win) = window.upgrade() {
                    win.set_sheet_review_busy(false);
                    done(&win, result);
                }
            });
        });
    }
}

/// Connects Export and the worksheet check to the window.
pub(crate) fn wire_export_callbacks(win: &MainWindow, state: &Arc<Mutex<GuiState>>) {
    let open: Open = Arc::new(Mutex::new(None));
    let runner = Runner {
        window: win.as_weak(),
        busy: Arc::new(AtomicBool::new(false)),
    };

    let (st, run, slot) = (Arc::clone(state), runner.clone(), Arc::clone(&open));
    win.on_export_deliverable_docx(move || {
        let job = {
            let guard = lock_state(&st);
            guard.jobs.get(guard.selected_job).cloned()
        };
        let Some(job) = job else {
            run.say("No assignment selected to export.");
            return;
        };
        let slot = Arc::clone(&slot);
        run.run(
            "Exporting...",
            move || begin(job, &slot),
            |win, outcome| match outcome {
                Started::Check(report) => {
                    show(win, &report);
                    win.set_show_sheet_review(true);
                    win.set_status_message(
                        "Check where the answers are, then save the worksheet.".into(),
                    );
                }
                Started::Over(message) => win.set_status_message(SharedString::from(message)),
            },
        );
    });

    let (run, slot) = (runner.clone(), Arc::clone(&open));
    win.on_sheet_move_off(move |row| {
        let slot = Arc::clone(&slot);
        run.run(
            "Changing the worksheet...",
            move || move_off(&slot, row),
            |win, outcome| match outcome {
                Ok(report) => {
                    show(win, &report);
                    win.set_status_message("Taken off the worksheet.".into());
                }
                Err(message) => win.set_status_message(SharedString::from(message)),
            },
        );
    });

    let (run, slot) = (runner.clone(), Arc::clone(&open));
    win.on_sheet_open_pages(move || {
        let slot = Arc::clone(&slot);
        run.run(
            "Opening the pages...",
            move || {
                let guard = held(&slot);
                let (job, draft) = guard.as_ref().ok_or("There is no worksheet to show.")?;
                let path = write_worksheet_preview(job, draft)?;
                open_file_in_os(&path)
            },
            |win, outcome: Result<(), String>| {
                let text = outcome.map_or_else(|e| e, |()| "Opened the worksheet pages.".into());
                win.set_status_message(SharedString::from(text));
            },
        );
    });

    let (run, slot) = (runner.clone(), Arc::clone(&open));
    win.on_sheet_save(move || {
        let slot = Arc::clone(&slot);
        run.run(
            "Saving...",
            move || {
                let mut guard = held(&slot);
                let (job, draft) = guard.take()?;
                Some(exported(&job, save_worksheet(&job, &draft)))
            },
            |win, message| {
                win.set_show_sheet_review(false);
                if let Some(message) = message {
                    win.set_status_message(SharedString::from(message));
                }
            },
        );
    });

    win.on_sheet_cancel(move || {
        // While something runs, the worksheet is in use.
        if runner.busy.load(Ordering::Acquire) {
            return;
        }
        *held(&open) = None;
        if let Some(win) = runner.window.upgrade() {
            win.set_show_sheet_review(false);
        }
        runner.say("The worksheet was not saved.");
    });
}

/// What a started export leads to.
enum Started {
    /// A worksheet to look over.
    Check(PdfFillReport),
    /// The export is over, and this is what to tell the student.
    Over(String),
}

fn begin(job: GuiJob, slot: &Open) -> Started {
    let saved = match start_export(&job) {
        Ok(Export::Review(draft)) => {
            let report = draft.report().clone();
            *held(slot) = Some((job, *draft));
            return Started::Check(report);
        }
        Ok(Export::Draft(path)) => {
            return Started::Over(format!(
                "{} No answer had a clear place on the PDF, so this is the whole draft.",
                exported(&job, Ok(path))
            ));
        }
        Ok(Export::Done(path)) => Ok(path),
        Err(err) => Err(err),
    };
    Started::Over(exported(&job, saved))
}

fn move_off(slot: &Open, row: i32) -> Result<PdfFillReport, String> {
    let mut guard = held(slot);
    let (_, draft) = guard.as_mut().ok_or("There is no worksheet to change.")?;
    let placed = usize::try_from(row)
        .ok()
        .and_then(|row| draft.report().placements.get(row))
        .ok_or("That answer is no longer on the worksheet.")?;
    let item = placed.item;
    draft.move_to_answer_page(item).map_err(|e| e.to_string())?;
    Ok(draft.report().clone())
}

/// Lists what is on the worksheet, and says how many answers are not.
fn show(win: &MainWindow, report: &PdfFillReport) {
    let rows: Vec<SheetPlacementRow> = report
        .placements
        .iter()
        .map(|p| SheetPlacementRow {
            label: SharedString::from(&p.label),
            question: SharedString::from(&p.question),
            detail: SharedString::from(format!("page {}, '{}'", p.page, p.text)),
        })
        .collect();
    win.set_sheet_placements(ModelRc::new(VecModel::from(rows)));
    let mut notes = Vec::new();
    let headers: Vec<&str> = report
        .unfilled_fields
        .iter()
        .map(|n| n.label.as_str())
        .filter(|l| matches!(*l, "Name" | "Date"))
        .collect();
    if !headers.is_empty() {
        let names = headers.join(", ");
        notes.push(format!("Not on the sheet: {names}. Write them yourself."));
    }
    for (labels, what) in [
        (&report.on_answer_pages, "On the answer page"),
        (&report.not_placed, "Not in the PDF"),
        (
            &report.unanswered,
            "Printed on the sheet, but without an answer",
        ),
    ] {
        if !labels.is_empty() {
            let names: Vec<&str> = labels.iter().map(|n| n.label.as_str()).take(12).collect();
            let more = if labels.len() > names.len() {
                " and more"
            } else {
                ""
            };
            notes.push(format!("{what}: {}{more}.", names.join(", ")));
        }
    }
    win.set_sheet_review_note(SharedString::from(notes.join("\n")));
}

/// Says where the exported file is, and where to read what is not on the sheet.
fn exported(job: &GuiJob, outcome: Result<PathBuf, String>) -> String {
    match outcome {
        Ok(path) => {
            let name = path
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
