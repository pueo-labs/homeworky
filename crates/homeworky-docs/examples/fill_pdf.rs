//! Fills a PDF worksheet from a job's `answers.json` without the desktop app:
//!
//! `cargo run -p homeworky-docs --example fill_pdf -- worksheet.pdf answers.json out-folder`

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use homeworky::paths::{MAX_TEXT_FILE_BYTES, read_bounded_text_file};
use homeworky_docs::DocError;
use homeworky_docs::pdf_form::{FilledWorksheet, PdfAnswers, fill_job_worksheet};

fn run(pdf: &str, answers: &str, out: &str) -> Result<Option<FilledWorksheet>, DocError> {
    let raw = read_bounded_text_file(Path::new(answers), MAX_TEXT_FILE_BYTES)?;
    let answers = PdfAnswers::from_answers_json(&raw)?;
    let pdf = PathBuf::from(pdf);
    let name = pdf
        .file_stem()
        .map_or_default(|s| s.to_string_lossy().into_owned());
    fill_job_worksheet(&[pdf], Path::new(out), &name, &answers, false)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [pdf, answers, out] = args.as_slice() else {
        eprintln!("usage: fill_pdf worksheet.pdf answers.json out-folder");
        return ExitCode::from(2);
    };
    match run(pdf, answers, out) {
        Ok(filled) => {
            if let Some(filled) = filled {
                println!("{}\n\n{}", filled.path.display(), filled.report.summary());
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}
