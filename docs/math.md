# Math in drafts

Models write formulas as LaTeX, such as `$\frac{1}{2}$`. homeworky turns that into something a person can read, edit and check.

## What you get

| Where | What a formula becomes |
| --- | --- |
| Desktop app, Document and Study Guide | Readable text: `x²`, `H₂O`, `√(10000) = 100`, `(a + b)/c` |
| Terminal app | The same readable text |
| `homeworky read` | Words: "x squared plus 2" |
| `Export .docx` in the desktop app | A native Word equation that can be edited |
| `homeworky run ... --docx` | A native Word equation, made by pandoc. Needs pandoc installed |
| `handoff.md`, Math check | Which equations were recomputed in full or in part, which look wrong, and which were not checked |

`deliverable.md` keeps the original LaTeX, so other tools can still read it.

Check any Markdown file with:

```console
homeworky check --formulas draft.md
```

It exits with 1 when an equation looks wrong. Add `--json` for a machine-readable list.

## What is supported

Delimiters: `$...$`, `$$...$$`, `\(...\)`, `\[...\]`, and a bare `\begin{align}` block. A script on a word, as in `H$_2$O` or `10$^{-3}$`, works too.

Fractions, powers, subscripts, roots, Greek letters, common operators, relations and arrows, `\text`, `\mathrm`, `\left` and `\right`, sums, products, integrals, limits, named functions, accents, binomials, matrices, cases, aligned steps, and everyday `\ce{...}` chemistry.

Anything else, such as `\underbrace` or a TikZ picture, is shown exactly as written. So is a formula over 8 KiB or nested more than 32 levels deep. Prices (`$5 and $10`), code blocks and inline code are left alone.

When dollar signs could also be prose or shell source, as in `5 $ + 10 $ = 15 $` or `kill $$; echo $$`, the text stays as it is.

Exponents without braces differ from TeX on purpose. `x^10` means x to the tenth, `x^1.5` x to the 1.5, and `x^-1` and `e^-x` take the minus sign with them, because that is what a writer means. `e^-kt` could mean two things, so it is shown as written. `run --docx` adds the braces before pandoc reads the formula.

In `\ce{...}` a minus at the end of a species is a charge (`Cl-`), and a minus between atoms is a bond (`CH3-CH3`). Forms such as `Fe+3` are shown as written.

## What is recomputed

Both sides of an `=` or `≈` must be plain calculations: numbers, `+ - × ÷`, fractions, whole-number powers, square roots, π, factorials, absolute values, percents, number words such as `million`, and common units. `3(-16) + 5 = -43` and `\sqrt{10000} = 100` are recomputed exactly.

An equation is listed as not checked, with the reason, when:

- it has a variable or a function such as `\sin`
- rounding may explain the difference, as in `10/3 = 3` or `1.33 - 1.25 = 0.083`
- units are mixed, missing or unknown, or the answer may use another unit, as in `1/4 = 25 cents`
- a percent is added to a plain number, as in `200 - 20% = 180`
- the decimal mark can be read two ways, as in `1.000 + 500 = 1.500`
- the text around it says that it is wrong, or uses binary, another base or clock arithmetic
- it only states a value

An answer must round to the nearest value. Exactly halfway may go up or to the even digit, so `3/4 = 0.8` and `1/8 = 0.12` pass and `3/4 = 0.7` is wrong. A longer decimal that was cut off or rounded up, such as `2/3 = 0.66`, gets a rounding note ("rounds to 0.67") and is not called wrong.

In a chain with at least one calculated step, two different plain numbers are wrong, as in `2 + 2 = 4 = 5`.

A chain such as `E = mc^2 = 2(3)^2 = 18` is listed as partly checked when only some of its steps could be recomputed.

The draft score from `eval --score` uses this same verdict for LaTeX formulas, so the two never disagree about one. It also recomputes arithmetic written as plain text, which the Math check does not read.

A passing check means that the arithmetic agrees. It does not mean that the right formula was used.
