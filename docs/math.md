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
| `handoff.md`, Math check | Which equations were recomputed, which look wrong, and which were not checked |

`deliverable.md` keeps the original LaTeX, so other tools can still read it.

Check any Markdown file with:

```console
homeworky check --formulas draft.md
```

It exits with 1 when an equation looks wrong. Add `--json` for a machine-readable list.

## What is supported

Delimiters: `$...$`, `$$...$$`, `\(...\)`, `\[...\]`, and a bare `\begin{align}` block.

Fractions, powers, subscripts, roots, Greek letters, common operators, relations and arrows, `\text`, `\mathrm`, `\left` and `\right`, sums, products, integrals, limits, named functions, accents, binomials, matrices, cases, aligned steps, and everyday `\ce{...}` chemistry.

Anything else, such as `\underbrace` or a TikZ picture, is shown exactly as written. So is a formula over 8 KiB or nested more than 32 levels deep. Prices (`$5 and $10`), code blocks and inline code are left alone.

Two things differ from TeX on purpose. `x^10` means x to the tenth, and `x^-1` means x to the minus one, because that is what a writer means by them.

## What is recomputed

Both sides of an `=` or `≈` must be plain calculations: numbers, `+ - × ÷`, fractions, whole-number powers, square roots, π, factorials, absolute values and common units. `3(-16) + 5 = -43` and `\sqrt{10000} = 100` are recomputed exactly.

An equation is listed as not checked, with the reason, when:

- it has a variable or a function such as `\sin`
- rounding may explain the difference, as in `10/3 = 3`
- units are mixed, missing or unknown
- the sentence says that it is wrong, or uses binary or clock arithmetic
- it only states a value

A passing check means that the arithmetic agrees. It does not mean that the right formula was used.
