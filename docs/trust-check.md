# The "Check these first" list

Every `handoff.md` opens with a short list of things to look at before anything else. `homeworky status`, the terminal app and the Checks panel of the desktop app show the same list. Agents get it as `check_first` from `homeworky status --json` and from the MCP job status.

## What it lists

Most serious first, at most ten items, each with the exact words of the draft. Each kind of problem gets a place before one kind fills the list.

1. A draft that stops early, questions of a worksheet without an answer, and problems that an earlier step reports.
2. Sources that are not in the assignment or in the supplied files: entries of a reference list, citations such as `(Smith, 2019)`, "according to a 2023 study", web addresses and DOIs. All of them are one item. A number such as `[S2]` is listed when it points to notes that the AI model wrote during the run.
3. Quotations that are not in the materials, including block quotes.
4. A price or measure that differs from the one in the assignment.
5. A calculation whose two sides are not equal.
6. Numbers with a currency, a percent sign or a unit that are not in the materials and cannot be worked out from them.
7. Names that may be a source or may be what the text is about, such as `Einstein (1905)`, `(Marlowe 42)`, a book title next to a person, or an institute in a sentence that reports something.
8. Gaps left to fill in, such as `[add your source]`.

A source counts as known when its author, its web address or DOI, or its whole title is in your materials. The title has to be written there as a title: in italics, in quotation marks, or as the name of a book in a task about a book. A source that only shares words with the topic is listed.

If nothing is found, the handoff says so in one sentence. Two counts follow: statements whose numbers and quotations are all in the materials, and statements that held nothing to compare. The full report is in `work/<job-id>/notes/trust-check.json`.

Words of the draft are shown as plain text, so a link or an image in a draft does not become one in the handoff.

## What it cannot do

- It looks nothing up. "This source is not in your materials" does not mean that the source is invented. It means that you should check it.
- It does not list dates, plain counts or names without a source. It does not know whether a fact from general knowledge is true.
- An invented work by an author whom your materials name counts as known, unless the year differs from the years given there.
- A right number given to the wrong thing is found only when the assignment ties the number to a clear word, such as "$1.00 off-peak".
- Some sources in running text are missed, above all a person without a work or year ("as one critic argues") and, in Japanese and Korean, works named in the middle of a sentence. In a trial with 72 invented sources in 20 drafts written by an AI model, the list missed 9.
- A title in quotation marks is listed as a quotation.
- A famous quotation written from memory is listed, because memory gets words wrong.
- When the assignment asks you to write a story, words in quotation marks are speech and are not compared. The list says so.
- The source patterns cover English, Spanish, French, German, Japanese and Korean. Other languages get the number checks and the plain reference list check only.

## What the writer is told

The prompts that write or rewrite a draft say never to invent a source, author, year, study or quotation, and to write `[add your source]` where a source is needed and none was supplied. Without supplied readings they also say to add no reference list and no citations unless the assignment asks for them. With readings, the draft cites them as `[S2]`. A model can still ignore that, which is why the list exists.
