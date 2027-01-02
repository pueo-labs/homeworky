# Filling in PDF worksheets

When an assignment is a PDF worksheet or form, homeworky can hand back a filled copy of that same PDF. The original is never changed.

## How to use it

Desktop app: attach the PDF, run the assignment, then choose **Export .docx** on the finished job. If the assignment is a worksheet and its original is a PDF, the export is a PDF in `output/<job-id>/`:

| File | Meaning |
| --- | --- |
| `<job-id>-filled.pdf` | Every answer is at its place on the worksheet |
| `<job-id>-with-answer-pages.pdf` | Some answers are on labeled pages added at the end |
| `<job-id>-partly-filled.pdf` | Some answers are not in the PDF at all |
| `<job-id>-filled-notes.txt` | What was written, what was not, and why |

Read the notes, then check the sheet before handing it in.

The `homeworky` command line program has no form filling, for Word files or for PDFs. In a source checkout, a small example program does the same job from a finished job's `answers.json`:

```console
cargo run -p homeworky-docs --example fill_pdf -- worksheet.pdf answers.json out-folder
```

## What gets filled

**PDFs with form fields.** Text boxes, long text boxes, checkboxes, radio buttons, drop-downs and lists. Each answer is saved as the field's value and also drawn, so it shows in ordinary viewers and in print. A box is matched to its question by its name, its description, or the question printed next to it.

**PDFs without form fields.** Answers go on blanks (`____`), drawn writing lines, an empty answer box or clear empty space under the question. For a lettered choice, the letter is circled. Name and date lines are filled too.

An answer is placed only when its question and its space are both clear. Otherwise it goes on an answer page that repeats the question, and the notes say why.

## What does not work

- **Scanned or rotated pages** have no text positions to rely on, so answers go on answer pages.
- **Tables** are not filled in cell by cell.
- **Letters.** Western and Central European letters, Greek and common math signs are drawn. Japanese, Chinese, Korean, Arabic, Hebrew, Cyrillic and emoji are not. Such an answer is left out of the PDF and listed in the notes. Raised digits other than 1, 2 and 3 are written like `x^4`.
- **Boxes that already hold text**, read-only boxes and signature boxes are left alone.
- **Form scripts** do not run, so a total that the form calculates does not update until a viewer recalculates it.

These files are refused with an explanation, and the draft is saved as a Word file instead: PDFs with a password or editing limits, signed PDFs (writing in one would break the signature), Adobe XFA forms, damaged files, files over 24 MB and files over 200 pages.

To keep the original for filling, a readable PDF, Word or OpenDocument assignment is now copied unchanged to `work/<job-id>/brief/` when it is attached in the desktop app. Files over 16 MB are read but not kept, so they cannot be filled.
