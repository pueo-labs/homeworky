//! A filled worksheet that a person can look over before it is saved.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::{
    DocError, FilledWorksheet, PdfAnswers, PdfFillReport, PdfItem, as_in_the_draft, build, export,
    refuse,
};

/// A worksheet filled in memory. Nothing is on disk until [`WorksheetDraft::save`].
#[derive(Clone, Debug)]
pub struct WorksheetDraft {
    source: PathBuf,
    answers: PdfAnswers,
    /// Whether the draft is a plain numbered list.
    listed: bool,
    output_dir: PathBuf,
    job_id: String,
    kept_off: BTreeSet<PdfItem>,
    bytes: Vec<u8>,
    report: PdfFillReport,
}

impl WorksheetDraft {
    /// Fills the PDF among `sources` that takes the most answers.
    ///
    /// With `only_if_in_place`, `None` is returned unless at least one answer has a place on a
    /// worksheet. A copy with nothing but the name and the date on it helps nobody.
    ///
    /// # Errors
    ///
    /// Returns [`DocError`] with a plain explanation when no PDF could be filled.
    pub fn prepare(
        sources: &[PathBuf],
        output_dir: &Path,
        job_id: &str,
        answers: &PdfAnswers,
        only_if_in_place: bool,
    ) -> Result<Option<Self>, DocError> {
        let (answers, listed) = as_in_the_draft(answers, output_dir);
        let mut best: Option<Self> = None;
        let mut problem = refuse("There is no PDF to fill in.");
        let mut no_place = false;
        for source in sources {
            match build(source, (&answers, listed), &BTreeSet::new(), false) {
                Ok((bytes, report)) if report.written => {
                    let better = best.as_ref().is_none_or(|b| {
                        (report.answers_in_place(), report.placed.len())
                            > (b.report.answers_in_place(), b.report.placed.len())
                    });
                    if better {
                        best = Some(Self {
                            source: source.clone(),
                            answers: answers.clone(),
                            listed,
                            output_dir: output_dir.to_owned(),
                            job_id: job_id.to_owned(),
                            kept_off: BTreeSet::new(),
                            bytes,
                            report,
                        });
                    }
                }
                Ok(_) if only_if_in_place => no_place = true,
                Ok((_, report)) => {
                    let reason = report.not_placed.first().map_or("", |n| n.reason.as_str());
                    problem = DocError::Format(format!(
                        "No answer could be written into the PDF. {reason}"
                    ));
                }
                Err(err) => problem = err,
            }
        }
        let Some(draft) = best else {
            return if no_place { Ok(None) } else { Err(problem) };
        };
        Ok((!only_if_in_place || draft.report.answers_in_place() > 0).then_some(draft))
    }

    /// What is written where at the moment.
    #[must_use]
    pub fn report(&self) -> &PdfFillReport {
        &self.report
    }

    /// Takes one answer off the worksheet and puts it on an answer page. A name or date is only
    /// taken off.
    ///
    /// # Errors
    ///
    /// Returns [`DocError`] when the PDF can no longer be read. The draft then stays as it was.
    pub fn move_to_answer_page(&mut self, item: PdfItem) -> Result<(), DocError> {
        let mut kept_off = self.kept_off.clone();
        kept_off.insert(item);
        let (bytes, report) = build(&self.source, (&self.answers, self.listed), &kept_off, false)?;
        (self.kept_off, self.bytes, self.report) = (kept_off, bytes, report);
        Ok(())
    }

    /// The same PDF with a frame around everything that was written on the worksheet.
    ///
    /// # Errors
    ///
    /// Returns [`DocError`] when the PDF can no longer be read.
    pub fn preview(&self) -> Result<Vec<u8>, DocError> {
        let (bytes, report) = build(
            &self.source,
            (&self.answers, self.listed),
            &self.kept_off,
            true,
        )?;
        if report.written {
            Ok(bytes)
        } else {
            Err(refuse("Nothing is left to show."))
        }
    }

    /// Writes the PDF and its notes to the output folder.
    ///
    /// The file is named `<job-id>-filled.pdf` when every answer is in place,
    /// `<job-id>-with-answer-pages.pdf` when some are on added pages, and
    /// `<job-id>-partly-filled.pdf` when some are missing from it.
    ///
    /// An earlier export that someone changed is never touched: the new one gets a number. An
    /// earlier one that nobody changed is replaced, or renamed to `<job-id>-older-copy.pdf` when
    /// the new file has a different name.
    ///
    /// # Errors
    ///
    /// Returns [`DocError`] when nothing is left to write, or on I/O failure.
    pub fn save(&self) -> Result<FilledWorksheet, DocError> {
        let report = &self.report;
        if !report.written {
            return Err(refuse("Nothing is left to write into the PDF."));
        }
        let kind = if !report.not_placed.is_empty() || !report.unanswered.is_empty() {
            "partly-filled"
        } else if report.answer_pages_added > 0 {
            "with-answer-pages"
        } else {
            "filled"
        };
        let summary = report.summary();
        let (path, notes_path) =
            export::save(&self.output_dir, &self.job_id, kind, &self.bytes, &summary)?;
        Ok(FilledWorksheet {
            path,
            notes_path,
            report: report.clone(),
        })
    }
}
