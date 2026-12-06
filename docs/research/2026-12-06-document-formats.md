# Document formats for filled homework and composed essays

Read 2026-12-06 (Pacific time). Tags are defined in [README](README.md). This is a short survey so the output wave can be planned. No format library is added in this change.

## Findings

### 1. A DOCX file is a ZIP package of XML. Forms are content controls or legacy fields.

Office Open XML is ECMA-376. The current listing is the 5th edition: Part 1, Fundamentals and Markup Language Reference (December 2016), and Part 2, Open Packaging Conventions (December 2021). `[V]` https://ecma-international.org/publications-and-standards/standards/ecma-376/

Part 1 defines structured document tags (`w:sdt`) as content controls that wrap block, inline, row, or cell content, with properties and content in `w:sdtPr` and `w:sdtContent` (section 17.5.2.29 and neighbours). `[V]` from an ECMA-376-1:2016 excerpt of those clauses. Legacy form fields store properties in `w:ffData` on a field begin character and use the field codes FORMTEXT, FORMCHECKBOX, and FORMDROPDOWN (section 17.16.17). `[V]` from the same section text as published at https://ooxml.info/docs/17/17.16/17.16.17/ (last updated 2025-11-19 on that page). The official host remains the ECMA-376 Part 1 download.

Filling a DOCX form means unpacking the package, writing values into those controls or field results, and packing it again, without changing the rest of the document. Composing a new essay as DOCX means writing a package that follows the assignment's heading, header, and page rules.

Rust's standard library has no ZIP or XML writer. A fill or compose path would need at least a ZIP crate, a system unzip/zip tool, or an external document tool. That choice is an [open question](../open-questions.md).

### 2. An ODT file is also a package of XML. Forms live outside the text flow.

OpenDocument 1.3 is an OASIS Standard dated 27 April 2021. Part 3 (schema) is at https://docs.oasis-open.org/office/OpenDocument/v1.3/os/part3-schema/OpenDocument-v1.3-os-part3-schema.html and Part 2 defines the package. `[V]`

Chapter 13: a form is a container for controls (text boxes, check boxes, lists). Controls sit in a `form:form`, are positioned by drawing shapes, may nest, and "are not connected with the text flow and layout of a document." A text control can carry `form:current-value` (attribute 19.262 in the same part). `[V]`

Filling an ODT form is the same shape of work as DOCX: edit XML inside a package, leave the rest alone.

### 3. PDF forms are AcroForms. A scanned worksheet is not a form.

The current PDF standard is ISO 32000-2:2020 (PDF 2.0), listed at https://www.iso.org/standard/75839.html. A direct fetch of that catalogue page and of the PDF Association's ISO 32000-2 page returned 403, so finer points (including a "confirmed in 2026" note from a search snippet) are not verified from a full page read. `[S]`

Interactive form fields are the document catalog's AcroForm dictionary and the field values (`/V` and related entries). XML Forms Architecture (XFA) is widely described as deprecated in PDF 2.0. `[S]` until the ISO text is read. Filling a real AcroForm is a different problem from writing OOXML: it means updating field dictionaries and, in practice, appearance streams so a reader shows the value.

A scanned or image-only worksheet has no fields to fill. That case needs an overlay, a new document, or a human-filled printout, and should be called out as unsupported or later work rather than silently producing a look-alike PDF.

### 4. Markdown-to-DOCX is a well-trodden compose path, usually through pandoc.

The pandoc manual (https://pandoc.org/MANUAL.html) states that pandoc converts between markup and word-processing formats, including Markdown and Word docx, via `--from` / `--to` or by guessing from file extensions. Conversions from pandoc's Markdown to other formats "aspire to be perfect"; conversions from formats more expressive than that Markdown "can be expected to be lossy," and formatting details such as margin size may not be preserved. `[V]`

pandoc is a system binary, not a Rust crate. Using it would be an optional tool on PATH, in the same spirit as driving official AI CLIs, not a new Cargo dependency. A reference `.docx` can be passed to preserve more house formatting, which may help with assignment templates. Perfect visual identity with an arbitrary school template is not something the manual promises.

## Recommendation (judgment)

- Add no format crate in this change.
- First compose path: write a clean plain-text or Markdown deliverable in `output/`, with header, name, and date. Optionally shell out to pandoc when it is installed, to produce a `.docx` from that draft.
- First fill path: detect DOCX content controls and legacy fields, and ODT `form:current-value` controls, with a small package-edit implementation. Prefer a single ZIP dependency or a system zip tool over a full document SDK. Log any crate in the open question and wait for a decision.
- PDF AcroForm filling comes later. Image-only PDFs are out of scope for fill-in until a later decision.
- retonr's own DOCX work is a later bounded format in retonr's roadmap (0.7). homeworky must not duplicate that editor. It writes or fills a file, then may hand plain text to retonr for the wording pass before filling the document.
