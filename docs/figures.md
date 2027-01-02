# Figures

homeworky draws figures from a small description of the data, called a spec. The app computes every position, so the picture always matches the numbers. A spec that is wrong or impossible is refused with a reason. It is never guessed or quietly changed.

## Use it

```text
homeworky figure graph.json                      writes graph.svg next to the spec
homeworky figure graph.json --out pets.svg       writes to a name you choose
homeworky figure - --out pets.svg < graph.json   reads the spec from standard input
homeworky figure graph.json --json               prints kind, title, alt text and path as JSON
homeworky figure --list                          lists the kinds
homeworky figure --example triangle              prints a working spec to start from
```

The exit code is 0 when the figure was drawn, 1 when the spec was refused and 2 for wrong usage. An existing SVG is only replaced when homeworky drew it and nobody changed it since.

In a draft, put the same JSON in a fenced code block with the language `figure`. At delivery each block becomes `output/<job-id>/figures/figure-1.svg`, with its spec beside it as `figure-1.json`, and the deliverable shows the image with its alt text. A block that cannot be drawn leaves a line in the deliverable and the reason in `handoff.md`. So does every block when the `figures` folder cannot be written.

A block ends after its JSON object. Text inside the block, or after a block whose closing fence is missing, stays in the deliverable. Blocks in a quote are drawn, and a `markdown` fence around figure blocks is removed. A figure block inside any other code block is left as text, and `handoff.md` says so.

When an assignment asks for a graph, diagram or drawing, the draft writer is told how to write these blocks.

The Word export from the desktop app shows the figures as pictures and saves a PNG copy of each one in the same `figures` folder.

## Rules for every kind

- `kind` and `title` are required. Unknown or repeated fields are refused.
- A number can be written as a number or as text such as `"3/4"`, `"1 1/2"` or `"2*pi"`. Text keeps the fraction in the label.
- A label that states a number must match the value it labels, up to the rounding in the label. This covers points and jumps on a number line, fractions, sides, angles, and the radius or diameter of a circle. It reads forms such as `5 cm`, `x = 5`, `1 1/2`, `75%`, `1,500`, `5√2` and `π/2`. A jump label with a sign must have the right sign.
- On the plane, a label such as `y = 2x + 1` on a line or function must be the equation of that curve, and a point label such as `(2, 5)` must be its place.
- Other labels are shown as written and not checked. That includes names and algebra such as `x`, `3x + 2` or `Day 7`, equations in other forms such as `2x + 3y = 6`, and the labels of intervals, segments, vectors, polygons and diagrams.
- A label such as `x` or `?` keeps the value secret: neither the picture nor the alt text gives it away.
- Labels hold at most 120 characters, and a spec at most 64 KiB.
- If labels cannot be placed without overlapping, the figure is refused with the label named.
- SVG files hold no scripts, links or outside references. Colors differ in brightness as well as hue, and lines also differ by dash pattern, so figures work in grayscale.

## Counting

`objects`: `groups` with `count`, and optional `label`, `shape` (circle, square, triangle, star, heart, apple, flower) and `crossed_out`. Optional `operator` (`+`, `-`, `and`), `per_row` and `show_counts`.

```json
{"kind":"objects","title":"5 - 2 = 3","groups":[{"count":5,"label":"apples","shape":"apple","crossed_out":2}]}
```

`ten_frame`: `count` for one number up to 100, or `counts` for several.

```json
{"kind":"ten_frame","title":"8 and 5 more","counts":[8,5]}
```

`fractions`: `items`, and `style` `bar` or `circle`. An item is a fraction, or an object with `shaded`, `parts` and `label`.

```json
{"kind":"fractions","title":"Compare","style":"circle","items":["2/3","5/4"]}
```

`number_line`: any of `points` (`value`, `label`, `open`), `intervals` (`from`, `to`, `from_open`, `to_open`, `label`; leave out one end for a ray) and `jumps` (`from`, `to`, `label`). Optional `min`, `max`, `step` and `unit`.

```json
{"kind":"number_line","title":"x is more than -2 and at most 3","min":-5,"max":5,"intervals":[{"from":-2,"to":3,"from_open":true}]}
```

## Charts

Charts need `x_label` and `y_label`. Put units in the label, as in `Height (cm)`. Use `null` for a missing value. It is shown as missing, never as zero.

`bar_chart`: `categories` with `values`, or `series` of `name`, `values` and optional `errors`. Optional `errors`, `error_label` and `horizontal`. Bars always start at zero. When every value is whole, so are the ticks.

```json
{"kind":"bar_chart","title":"Rain","x_label":"Month","y_label":"Rain (mm)","categories":["Jan","Feb","Mar"],"series":[{"name":"2023","values":[80,65,null]},{"name":"2024","values":[92,50,71]}]}
```

`line_chart` and `scatter`: `points` as `[x, y]` or `[x, y, error]`, or `series` of `name` and `points`. Optional `x_range`, `y_range`, `x_scale` and `y_scale` (`log`) and `error_label`. A line chart can use `categories` with `values` instead. A scatter chart can add `"fit":"linear"`, a computed least squares line with its equation, and R² unless all y values are equal. If the vertical axis does not include 0, a note says so.

```json
{"kind":"scatter","title":"Study time and score","x_label":"Hours","y_label":"Score (%)","points":[[1,62],[2,70],[4,81]],"fit":"linear"}
```

`histogram`: `data` with optional `bin_width` and `bin_start`, or `edges` of equal width with `counts`.

```json
{"kind":"histogram","title":"Heights","x_label":"Height (cm)","data":[150,152,158,161,163,170],"bin_width":5}
```

## Coordinate plane

`plane`: optional `x` and `y` ranges, and any of:

- `points`: `at`, `label`, `open`, `show_coordinates`
- `lines`: `slope` with `intercept`, or `through` two points, or `x` for a vertical line; optional `label`
- `functions`: `expr`, and optional `label`, `domain`, `dashed` and `shade` (`above`, `below`, `axis`)
- `segments`: `from`, `to`, `label`, `arrow` (use it for vectors)
- `polygons`: `points`, `label`

An expression may use `x`, `pi`, `e`, `+ - * / ^`, parentheses and sin, cos, tan, asin, acos, atan, sinh, cosh, tanh, sqrt, cbrt, abs, ln, log (base 10), exp, floor and ceil. Angles are in radians. Gaps and asymptotes are left open. `2pi` and `3e^x` are fine, but `x2` and `2e-3` are refused as unclear.

```json
{"kind":"plane","title":"Sine","x":["-2*pi","2*pi"],"y":[-2,2],"functions":[{"expr":"sin(x)"}],"points":[{"at":["pi/2",1],"label":"Peak","show_coordinates":false}]}
```

## Geometry

`triangle`: three of the sides `a`, `b`, `c` and the angles `A`, `B`, `C` in degrees, with at least one side. Side `a` is opposite angle `A`. Measures that fit two triangles, or none, are refused. Extra measures must agree up to rounding: whole sides and a right angle count as exact when others are worked out from them. Optional `unit`, `labels`, `vertices` and `show_computed`, which also shows the measures that were worked out.

```json
{"kind":"triangle","title":"Solve the triangle","a":9,"b":6,"C":110,"unit":"cm","show_computed":true}
```

`right_triangle`: two measures. `a` and `b` are the legs and `c` is the hypotenuse.

```json
{"kind":"right_triangle","title":"Find x","a":3,"b":4,"unit":"cm","labels":{"c":"x"}}
```

`rectangle`: `width` and `height`. Optional `unit`, `labels`, `diagonal` and `show_computed`.

```json
{"kind":"rectangle","title":"Garden","width":8,"height":5,"unit":"m","diagonal":true}
```

`circle`: `radius` or `diameter`. Optional `unit`, `label` and `center`.

```json
{"kind":"circle","title":"Pond","diameter":6,"unit":"m"}
```

`angles`: angles side by side, in degrees, counterclockwise from the right. Optional `vertex` and `rays`.

```json
{"kind":"angles","title":"Angles on a line","angles":[65,{"degrees":115,"label":"x"}],"vertex":"B"}
```

## Diagrams

`cycle` and `chain`: `steps` as text, or as objects with `label` and `note`. Optional `arrows_mean`. A cycle can have a `center`, and a chain can have a label for each arrow in `arrows`.

```json
{"kind":"chain","title":"A food chain","steps":["Grass","Rabbit","Fox"],"arrows_mean":"is eaten by"}
```

`timeline`: `events` with `when` and `label`. `when` is a year (negative for BCE), a date such as `1969-07-20`, or a number with a `unit` for the whole timeline. Dots are spaced to scale.

```json
{"kind":"timeline","title":"Steps to the moon","events":[{"when":1957,"label":"Sputnik 1"},{"when":"1969-07-20","label":"Apollo 11 lands"}]}
```

## Limits

- One font size and one page width. There are no 3D figures, box plots, pie charts, maps, circuits, free body diagrams or branching flowcharts.
- Text width is estimated, because the SVG uses whichever sans serif font the reader has. Labels keep a margin for this.
- The app checks that a figure is consistent and drawn to its data. It cannot know whether the data answers the question. Check the numbers listed in the spec.
- The desktop and terminal previews show the image line as text. Open the SVG, or the Word export, to see the picture.
