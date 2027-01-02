# Filling in PDF worksheets

When an assignment is a PDF worksheet or form, homeworky can hand back a filled copy of that same PDF. The original is never changed.

## How to use it

Desktop app: attach the PDF, run the assignment, then choose **Export File** on the finished job. If the assignment is a worksheet and its original is a PDF, the export is a PDF in `output/<job-id>/`:

| File | Meaning |
| --- | --- |
| `<job-id>-filled.pdf` | Every answer is at its place on the worksheet |
| `<job-id>-with-answer-pages.pdf` | Some answers or steps are on labeled pages added at the end |
| `<job-id>-partly-filled.pdf` | Some answers are not in the PDF at all |
| `<job-id>-filled-notes.txt` | What was written, what was not, and why |

Before the PDF is saved, the app lists every answer that is on the worksheet, such as `Question 3: page 1, 'Lima'`, with its question above it. It also says when the name, the date or an answer is not on the sheet:

- **Open the Pages** opens a copy in your PDF viewer with an orange frame around each answer. The app does not show the pages itself. The copy is `work/<job-id>/worksheet-preview.pdf`, and the next look replaces it.
- **Move to Answer Page** takes one answer off the worksheet and puts it on an answer page.
- **Save Worksheet** writes the files above. **Cancel** saves nothing.

The notes have the same list. Check the sheet before handing it in.

When the app is not sure what kind of work an assignment is, it asks. The PDF is filled only if the answer is to fill in the sheet.

If no answer has a clear place on the PDF, or the draft has no answers for it, the export is the whole draft as a Word file and not a PDF with only your name on it.

You can export again at any time. A filled file or its notes that you changed is never overwritten: the new export gets a number, such as `<job-id>-filled-2.pdf`. An earlier export that nobody changed is replaced. If the new one has a different name, the earlier one is renamed to `<job-id>-older-copy.pdf`.

The `homeworky` command line program has no form filling, for Word files or for PDFs. In a source checkout, a small example program does the same job from a finished job's `answers.json`:

```console
cargo run -p homeworky-docs --example fill_pdf -- worksheet.pdf answers.json out-folder
```

## What gets filled

**PDFs with form fields.** Text boxes, long text boxes, checkboxes, radio buttons, drop-downs and lists. Each answer is saved as the field's value and also drawn, so it shows in ordinary viewers and in print.

**PDFs without form fields.** Answers go on blanks (`____`), drawn writing lines, an empty answer box or clear empty space under the question. For a lettered choice, the letter is circled. Name and date lines are filled too.

### When an answer is written into a box

An answer in the wrong box is worse than one on an extra page. So an answer is written in only when the printed question, the position of the box and the name of the box in the form all fit together. In every other case it goes on an answer page that repeats the question, and the notes say why. Some examples:

- A box printed under question 1 but named `Answer2` is left empty.
- Boxes for a score, points, comments, a teacher, a parent or a due date are left empty. So is every box in a column with such a heading, and a blank followed by `/ 5` or `out of 4`.
- One box beside several questions is left empty.
- A question with several boxes is filled only when the answer names them, such as `a) 4; b) 5` or `x = 3, y = 5`. An answer such as `6, 10` for two blanks goes on an answer page.
- On a PDF without form fields, the whole page has to add up. If one blank or box is left over or could mean something else, the other answers of that kind on the page go on an answer page too. The same happens when some questions have a line or a box below them and others do not, or when the lines have different lengths.
- Empty space below the questions is used only on pages without any blanks, boxes, tables or figures.
- A choice is ticked or circled only when the answer is one of the printed choices and it is clear which side the labels are on. If the answer is `A` and the choices are `A) O` and `B) A`, neither is marked.
- A short reason after a choice, as in `B) Mercury. It is closest to the Sun.`, does not stop the choice from being marked when the letter and the words name the same choice. The notes then say that the reason is only in the draft. If the question or the sheet asks for a reason, it goes on an answer page. If letter and words disagree, nothing is marked.
- When an answer shows its steps and its blank is short, only the final answer goes in the blank and the steps go on an answer page. This needs one clear last result. After `x = 2` and `x = -2` the blank stays empty.
- An answer with a question number that is not the one printed there, such as `1. Lima` at question 3, goes on an answer page. So does one answer for two printed questions.
- A line marked `Answer:` far below its question is filled only when every question on the page has one such line after it.
- Words to underline, circle or connect are not written below the sentences.
- Words are never written into a figure or a space for a drawing, for example when a question says "draw" or "shade", or asks about a rectangle and there is an empty outline below it.
- The name and the date go only on a line in the header of the page. In `Formula: ____ Name: ____`, `Source: ____ Date: ____` or `Name: ____ Date of Birth: ____` they are left out.

What an answer says is never changed. Only the number of the question, bold marks and a repeated question are left out. An answer that the draft's answer list had to shorten is not written at all.

If the draft has no answer for a question, or the worksheet prints a question that the draft does not have, its box stays empty, the file is called `partly-filled` and the notes name the question.

## What does not work

- **Scanned or rotated pages** have no text positions to rely on, so answers go on answer pages.
- **Tables** work when they are form fields with one answer box per question. A table drawn on a page without form fields is filled only when each row has a numbered question first and one empty cell last, as under `Question` and `Your answer`.
- **Lists with only numbers**, as for a spelling test, are filled when they are in one column or the numbers in the draft's answer list are the printed ones.
- **Boxes above their question** are left empty, because they look the same as boxes below the question before.
- **Lines to measure, number lines, timelines and single small boxes** are treated as figures, so those answers go on an answer page.
- **Questions without a printed number** are filled only when the form itself describes the box with the same words.
- **Answers with several lines** are not squeezed into a box for one line.
- **Letters.** Western and Central European letters, Greek and common math signs are drawn. Japanese, Chinese, Korean, Arabic, Hebrew, Cyrillic and emoji are not. Such an answer is left out of the PDF and listed in the notes. Raised digits other than 1, 2 and 3 are written like `x^4`, and lowered digits like `log_2 8`, except in chemical formulas such as `H2O`.
- **Formulas** are written as plain text, such as `1/2` or `√x`. An answer with a formula that [homeworky cannot read](math.md) is left out of the PDF and listed in the notes.
- **Boxes that already hold text or a choice**, read-only boxes and signature boxes are left alone.
- **Form scripts** do not run, so a total that the form calculates does not update until a viewer recalculates it.

These files are refused with an explanation, and the draft is saved as a Word file instead: PDFs with a password or editing limits, signed PDFs (writing in one would break the signature), Adobe XFA forms, damaged files, files over 24 MB, files over 200 pages and files with so much on their pages that reading them would take too long.

To keep the original for filling, a readable PDF, Word or OpenDocument assignment is now copied unchanged to `work/<job-id>/brief/` when it is attached in the desktop app. Files over 16 MB and files attached through a symbolic link are read but not kept, so they cannot be filled.

A Word or OpenDocument worksheet is filled only when it has a field for every answer. Otherwise the export is the whole draft as a Word file.
