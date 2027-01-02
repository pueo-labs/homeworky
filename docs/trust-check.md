# The "Check these first" list

Every `handoff.md` opens with a short list of things to look at before anything else. `homeworky status`, the terminal app and the Checks panel of the desktop app show the same list. Agents get it as `check_first` from `homeworky status --json` and from the MCP job status.

## What it lists

Most serious first, at most ten items, each with the exact words of the draft:

1. A draft that stops early.
2. Sources that are not in the assignment or in the supplied files: entries of a reference list, citations such as `(Smith, 2019)`, "according to a 2023 study", web addresses and DOIs. A number such as `[S2]` is listed when it points to notes that the AI model wrote during the run.
3. Quotations that are not in the materials.
4. A price or measure that differs from the one in the assignment.
5. A calculation whose two sides are not equal.
6. Numbers with a currency, a percent sign or a unit that are not in the materials and cannot be worked out from them.
7. Gaps left to fill in, such as `[add your source]`.

If nothing is found, the handoff says so in one sentence. Statements whose numbers and quotations are all in the materials become one count. The full report is in `work/<job-id>/notes/trust-check.json`.

## What it cannot do

- It looks nothing up. "This source is not in your materials" does not mean that the source is invented. It means that you should check it.
- It does not list dates, plain counts or names without a source. It does not know whether a fact from general knowledge is true.
- A right number given to the wrong thing is found only when the assignment ties the number to a clear word, such as "$1.00 off-peak".
- A famous quotation written from memory is listed, because memory gets words wrong.
- The source patterns cover English, Spanish, French, German, Japanese and Korean. Other languages get the number checks and the plain reference list check only.

## What the writer is told

The prompts that write or rewrite a draft say never to invent a source, author, year, study or quotation, to add no reference list unless the assignment asks for one, and to write `[add your source]` where a source is needed and none was supplied. A model can still ignore that, which is why the list exists.
