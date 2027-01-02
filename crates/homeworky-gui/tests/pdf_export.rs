//! A PDF worksheet attached in the desktop app comes back as a filled copy of that PDF.

use std::fmt::Write as _;
use std::fs;
use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};

use homeworky::deliver::{VoiceOptions, run_voice_and_deliver};
use homeworky::fun::FunTone;
use homeworky::intake::{IntakeRequest, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileBind, ProfileStore};
use homeworky_docs::pdf::extract_pdf;
use homeworky_gui::GuiState;
use homeworky_gui::workspace::{build_intake_sources, export_job_docx};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

/// A one-page PDF with two questions and, if asked, a box under each.
fn worksheet(with_boxes: bool) -> Vec<u8> {
    let content = "BT /F1 14 Tf 72 720 Td (Math Worksheet) Tj ET\n\
        BT /F1 12 Tf 72 680 Td (1. Solve 2x + 3 = 11.) Tj ET\n\
        BT /F1 12 Tf 72 600 Td (2. Solve y - 4 = 5.) Tj ET\n";
    pdf_page(content, with_boxes)
}

/// A one-page PDF without form fields that prints each text at its height.
fn printed(lines: &[(u32, &str)]) -> Vec<u8> {
    let mut content = String::new();
    for (y, text) in lines {
        let text = text.replace('(', "\\(").replace(')', "\\)");
        let _ = writeln!(content, "BT /F1 12 Tf 72 {y} Td ({text}) Tj ET");
    }
    pdf_page(&content, false)
}

fn pdf_page(content: &str, with_boxes: bool) -> Vec<u8> {
    let page = "/Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
        /Resources << /Font << /F1 5 0 R >> >>";
    let box_at = |name: &str, y: u32| {
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T ({name}) /F 4 /Rect [90 {y} 300 {}] >>",
            y + 20
        )
    };
    let (catalog, annots) = if with_boxes {
        (
            " /AcroForm << /Fields [6 0 R 7 0 R] >>",
            " /Annots [6 0 R 7 0 R]",
        )
    } else {
        ("", "")
    };
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R{catalog} >>"),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        format!("<< {page}{annots} >>"),
        format!(
            "<< /Length {} >>\nstream\n{content}endstream",
            content.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    if with_boxes {
        objects.extend([box_at("Text1", 645), box_at("Text2", 565)]);
    }
    let mut out = "%PDF-1.7\n".to_owned();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        let _ = write!(out, "{} 0 obj\n{object}\nendobj\n", index + 1);
    }
    let start = out.len();
    let _ = write!(out, "xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1);
    for offset in &offsets {
        let _ = writeln!(out, "{offset:010} 00000 n ");
    }
    let _ = write!(
        out,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n",
        offsets.len() + 1
    );
    out.into_bytes()
}

/// Attaches `pdf`, delivers a draft and exports it. Returns the result and the job's folders.
fn run(root: &Path, pdf: &[u8]) -> (Result<PathBuf, String>, PathBuf, PathBuf) {
    run_file(root, "math worksheet.pdf", pdf)
}

fn run_file(root: &Path, name: &str, file: &[u8]) -> (Result<PathBuf, String>, PathBuf, PathBuf) {
    run_draft(root, name, file, "1. x = 4\n2. y = 9\n")
}

fn run_draft(
    root: &Path,
    name: &str,
    file: &[u8],
    draft: &str,
) -> (Result<PathBuf, String>, PathBuf, PathBuf) {
    let data = DataDir::new(root.join("data"));
    let profile = Profile {
        id: "alex".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(8),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let attached = root.join(name);
    fs::write(&attached, file).expect("write");
    let mut state = GuiState::load(data.clone());
    state.handle_dropped_paths(&[attached]);
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "math".into(),
            sources: build_intake_sources(&state.staged_files, "", false),
            explicit_date: Some("2027-01-05".into()),
            level_override: None,
            today: CivilDate {
                year: 2027,
                month: 1,
                day: 5,
            },
        },
    )
    .expect("intake");
    assert!(
        intake
            .requirements
            .open_gaps
            .iter()
            .all(|g| !format!("{g:?}").contains("attachment")),
        "a readable file must not be reported as unread"
    );
    fs::write(intake.layout.draft_dir().join("full-draft.md"), draft).expect("draft");
    run_voice_and_deliver(
        &intake.layout,
        &intake.requirements,
        &ProfileBind::read_from_job(&intake.layout).expect("bind"),
        None,
        1,
        &VoiceOptions {
            retonr_binary: None,
            export_docx: false,
            fun_tone: FunTone::Plain,
        },
    )
    .expect("deliver");
    let state = GuiState::load(data);
    let job = state.jobs.iter().find(|j| j.job_id == "math").expect("job");
    let (output, brief) = (job.output_dir.clone(), intake.layout.brief_dir());
    (export_job_docx(job), output, brief)
}

fn temp_root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("homeworky-pdf-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    root
}

#[test]
fn attached_pdf_form_is_exported_as_a_filled_copy() {
    let root = temp_root("form");
    let pdf = worksheet(true);
    let (exported, output, brief) = run(&root, &pdf);
    let exported = exported.expect("export");
    assert_eq!(exported, output.join("math-filled.pdf"));
    let fields = extract_pdf(&exported).expect("extract").form_fields;
    let values: Vec<&str> = fields.iter().map(|f| f.current_value.as_str()).collect();
    assert_eq!(values, ["x = 4", "y = 9"]);
    let notes = fs::read_to_string(output.join("math-filled-notes.txt")).expect("notes");
    assert!(
        notes.contains("- Question 1: page 1, 'x = 4'\n- Question 2: page 1, 'y = 9'"),
        "{notes}"
    );
    let original = fs::read_dir(brief)
        .expect("brief")
        .map(|e| e.expect("entry").path())
        .find(|p| p.extension().is_some_and(|e| e == "pdf"))
        .expect("original kept");
    assert_eq!(
        fs::read(original).expect("read"),
        pdf,
        "original must stay as it was"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_question_without_an_answer_is_named_and_its_box_stays_empty() {
    let root = temp_root("missing");
    let (exported, output, _) = run_draft(&root, "math.pdf", &worksheet(true), "2. y = 9\n");
    let exported = exported.expect("export");
    assert_eq!(exported, output.join("math-partly-filled.pdf"));
    let fields = extract_pdf(&exported).expect("extract").form_fields;
    let values: Vec<&str> = fields.iter().map(|f| f.current_value.as_str()).collect();
    assert_eq!(values, ["", "y = 9"]);
    let notes = fs::read_to_string(output.join("math-filled-notes.txt")).expect("notes");
    assert!(
        notes.contains("Question 1: The draft has no answer for it."),
        "{notes}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_worksheet_that_takes_no_answer_exports_the_whole_draft() {
    // The boxes are told apart by nothing, so no answer can be placed.
    let pdf = String::from_utf8(worksheet(true)).expect("ascii");
    let pdf = pdf.replace("/Rect [90 565 300 585]", "/Rect [90 665 300 685]");
    let named = pdf.replace("(Math Worksheet)", "(Name: ________)");
    for (tag, pdf, draft) in [
        ("none", named.as_str(), "1. x = 4\n2. y = 9\n"),
        ("no-questions", pdf.as_str(), "x is 4 and y is 9\n"),
    ] {
        let root = temp_root(tag);
        let (exported, output, _) = run_draft(&root, "math.pdf", pdf.as_bytes(), draft);
        assert_eq!(exported.expect("export"), output.join("math.docx"), "{tag}");
        let _ = fs::remove_dir_all(&root);
    }
}

/// A name, the printed lines, the draft, the file that comes out and what its notes say.
type Case = (
    &'static str,
    &'static [(u32, &'static str)],
    &'static str,
    &'static str,
    &'static [&'static str],
);

/// From the PDF through intake, a draft and the export. Each case has what the notes must say.
#[test]
fn ordinary_sheets_go_all_the_way_from_pdf_to_filled_copy() {
    let cases: [Case; 5] = [
        (
            "blank-first",
            &[
                (740, "Science Worksheet. Fill in the blank."),
                (700, "1. Water boils at ________ degrees."),
                (670, "2. ________ slows a sliding box."),
            ],
            "1. 100\n2. Friction\n",
            "math-filled.pdf",
            &["page 1, '100'", "page 1, 'Friction'"],
        ),
        (
            "choices",
            &[
                (740, "Space Worksheet"),
                (700, "1. Which planet is closest to the Sun?"),
                (684, "A) Venus"),
                (668, "B) Mercury"),
                (630, "2. Which planet has large rings?"),
                (614, "A) Saturn"),
                (598, "B) Mars"),
            ],
            "1. B) Mercury. It is closest to the Sun.\n2. B) Saturn. It has rings of ice.\n",
            "math-with-answer-pages.pdf",
            // The letter and the words of the second answer disagree.
            &["page 1, 'B) Mercury'", "- Question 2"],
        ),
        (
            "steps",
            &[
                (740, "Algebra Worksheet. Solve for x."),
                (700, "1. 3x + 4 = 19   x = ________"),
                (650, "2. 2x - 7 = 9   x = ________"),
            ],
            "1. 3x = 15\n   x = 5\n2. 2x = 16\n   x = 8\n",
            "math-with-answer-pages.pdf",
            &["page 1, '5'", "page 1, '8'"],
        ),
        (
            "birth",
            &[
                (740, "Name: ____________ Date of Birth: ____________"),
                (700, "1. What is 3 + 4? ________"),
                (670, "2. What is 5 + 1? ________"),
            ],
            "1. 7\n2. 6\n",
            "math-filled.pdf",
            &["page 1, '7'", "page 1, '6'"],
        ),
        (
            "underline",
            &[
                (740, "Grammar Worksheet. Underline the verb."),
                (700, "1. The dog ran home."),
                (600, "2. Birds sing at dawn."),
            ],
            "1. ran\n2. sing\n",
            "math.docx",
            &[],
        ),
    ];
    check(&cases);
}

/// The same with the numbers of the sheet: several on a row, left out, odd, bare or with parts.
#[test]
fn answers_stay_at_their_printed_number_from_pdf_to_filled_copy() {
    let cases: [Case; 5] = [
        (
            "rows",
            &[
                (740, "Math Worksheet"),
                (700, "1. 3 + 4 = ________   2. 5 + 1 = ________"),
                (660, "3. 2 + 8 = ________   4. 9 + 9 = ________"),
            ],
            "1. 7\n2. 6\n3. 10\n4. 18\n",
            "math-filled.pdf",
            &[
                "Question 1: page 1, '7'",
                "Question 2: page 1, '6'",
                "Question 3: page 1, '10'",
                "Question 4: page 1, '18'",
            ],
        ),
        (
            "left-out",
            &[
                (740, "Spanish Worksheet"),
                (700, "1. ser (yo) ________   2. ser (ella) ________"),
                (660, "3. ir (yo) ________   4. ir (ella) ________"),
            ],
            "1. soy\n2. es\n4. va\n",
            "math-partly-filled.pdf",
            // The answer after the missing one stays at its own number.
            &[
                "Question 2: page 1, 'es'",
                "Question 4: page 1, 'va'",
                "- Question 3",
            ],
        ),
        (
            "odd",
            &[
                (740, "Math Worksheet. Odd problems only."),
                (700, "1. 7 x 8 = ________"),
                (670, "3. 9 x 6 = ________"),
                (640, "5. 12 x 4 = ________"),
            ],
            "1. 56\n3. 54\n5. 48\n",
            "math-filled.pdf",
            &["Question 3: page 1, '54'", "Question 5: page 1, '48'"],
        ),
        (
            "spelling",
            &[
                (740, "Spelling Worksheet"),
                (700, "1. ________________   4. ________________"),
                (660, "2. ________________   5. ________________"),
                (620, "3. ________________   6. ________________"),
            ],
            "1. because\n2. friend\n3. school\n4. people\n5. thought\n6. enough\n",
            "math-filled.pdf",
            &[
                "Question 2: page 1, 'friend'",
                "Question 4: page 1, 'people'",
            ],
        ),
        (
            "parts",
            &[
                (740, "Exit Ticket Worksheet"),
                (700, "1. What is the slope of y = 3x + 2? ________"),
                (670, "2. A line passes through two points."),
                (650, "a) Find the slope. ________"),
                (630, "b) Find the height at zero. ________"),
            ],
            "1. 3\n2. a) 2; b) 1\n",
            "math-filled.pdf",
            &["Question 1: page 1, '3'", "Question 2: page 1, 'a) 2 b) 1'"],
        ),
    ];
    check(&cases);
}

fn check(cases: &[Case]) {
    for &(tag, lines, draft, file, notes) in cases {
        let root = temp_root(tag);
        let (exported, output, _) = run_draft(&root, "sheet.pdf", &printed(lines), draft);
        assert_eq!(exported.expect("export"), output.join(file), "{tag}");
        let text = fs::read_to_string(output.join("math-filled-notes.txt")).unwrap_or_default();
        for note in notes {
            assert!(text.contains(note), "{tag} needs {note}: {text}");
        }
        let on_sheet = text.split("On the answer pages").next().unwrap_or_default();
        assert!(!on_sheet.contains("Saturn"), "{tag}: {text}");
        assert!(!on_sheet.contains("Name: page"), "{tag}: {text}");
        let _ = fs::remove_dir_all(&root);
    }
}

#[test]
fn several_lines_of_an_answer_stay_several_lines() {
    let root = temp_root("lines");
    let draft = "1. First add.\n   Then halve.\n2. y = 9\n";
    let (exported, _, _) = run_draft(&root, "math.pdf", &worksheet(false), draft);
    let text = extract_pdf(&exported.expect("export"))
        .expect("extract")
        .text;
    assert!(
        text.contains("First add.") && text.contains("Then halve."),
        "{text}"
    );
    assert!(!text.contains('|'), "{text}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn attached_flat_pdf_is_filled_on_the_page() {
    let root = temp_root("flat");
    let (exported, output, _) = run(&root, &worksheet(false));
    let exported = exported.expect("export");
    assert_eq!(exported, output.join("math-filled.pdf"));
    let text = extract_pdf(&exported).expect("extract").text;
    assert!(text.contains("x = 4") && text.contains("y = 9"), "{text}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_pdf_that_cannot_be_filled_gives_a_reason_and_a_word_copy() {
    let root = temp_root("signed");
    let pdf = String::from_utf8(worksheet(true)).expect("ascii");
    // Same length, so the offsets stay valid.
    let signed = pdf.replace("/FT /Tx /T (Text2) /F 4", "/FT/Sig/T(Text2)/V<<>> ");
    assert_eq!(signed.len(), pdf.len());
    assert_ne!(signed, pdf);
    let (exported, output, _) = run(&root, signed.as_bytes());
    let message = exported.expect_err("must explain");
    assert!(
        message.contains("signature") && message.contains("math.docx"),
        "{message}"
    );
    assert!(output.join("math.docx").is_file());
    assert!(!output.join("math-filled.pdf").exists());
    let _ = fs::remove_dir_all(&root);
}

/// A Word worksheet or an `OpenDocument` one whose only control is the student's name.
fn name_only_worksheet(word: bool) -> Vec<u8> {
    let questions = [
        "Name:",
        "1. Solve 2x + 3 = 11. ____",
        "2. Solve y - 4 = 5. ____",
    ];
    let files = if word {
        let text = questions.iter().fold(String::new(), |mut out, q| {
            let _ = write!(out, "<w:p><w:r><w:t>{q}</w:t></w:r></w:p>");
            out
        });
        vec![(
            "word/document.xml",
            format!(
                "<?xml version=\"1.0\"?><w:document \
                 xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>\
                 {text}<w:sdt><w:sdtPr><w:tag w:val=\"student_name\"/></w:sdtPr><w:sdtContent>\
                 <w:p><w:r><w:t>[name]</w:t></w:r></w:p></w:sdtContent></w:sdt></w:body></w:document>"
            ),
        )]
    } else {
        let text = questions.iter().fold(String::new(), |mut out, q| {
            let _ = write!(out, "<text:p>{q}</text:p>");
            out
        });
        vec![
            (
                "mimetype",
                "application/vnd.oasis.opendocument.text".to_owned(),
            ),
            (
                "content.xml",
                format!(
                    "<?xml version=\"1.0\"?><office:document-content \
                     xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
                     xmlns:form=\"urn:oasis:names:tc:opendocument:xmlns:form:1.0\" \
                     xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\">\
                     <office:body><office:text><office:forms><form:form>\
                     <form:text form:name=\"student_name\" form:current-value=\"\"/>\
                     </form:form></office:forms>{text}</office:text></office:body>\
                     </office:document-content>"
                ),
            ),
        ]
    };
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in files {
        let stored =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        zip.start_file(name, stored).expect("start");
        zip.write_all(text.as_bytes()).expect("write");
    }
    zip.finish().expect("finish").into_inner()
}

#[test]
fn a_worksheet_without_boxes_for_the_answers_exports_the_whole_draft() {
    for (word, name) in [(true, "sheet.docx"), (false, "sheet.odt")] {
        let root = temp_root(name);
        let (exported, output, _) = run_file(&root, name, &name_only_worksheet(word));
        let exported = exported.expect("export");
        assert_eq!(exported, output.join("math.docx"), "{name}");
        let text = homeworky_docs::docx::extract_docx(&exported)
            .expect("read")
            .text;
        assert!(text.contains("x = 4") && text.contains("y = 9"), "{text}");
        let _ = fs::remove_dir_all(&root);
    }
}
