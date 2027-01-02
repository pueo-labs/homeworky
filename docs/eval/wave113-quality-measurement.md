# Wave 113: measuring drafts, fewer false alarms, faster worksheets

Live local runs on January 1, 2027, at $0, with `qwen3.6:35b`, an 8K window and thinking off. The laptop was busy with other work, so treat every time as rough. Samples are small. No second model family was installed, so no other model judged these drafts, and no person graded them.

**Results**

- A new measurement gives a sorted word list or a copy of the assignment at most a quarter of the facts a real answer uses, on all 29 examples that supply facts. The old keyword score gave a word list 100 on the five assignments tried.
- Reviewer, on drafts held out until the end: false alarms went from 13 to 0. Catches went from 7 of 9 to 6 of 9 on the first run, and to 7 of 9 after one fix that the run exposed.
- A short worksheet took 90 seconds instead of 14 minutes, with every answer right.
- Agent mode is still not shown to be better than one plain call.

## What is measured

`homeworky eval --score draft.md --example 14` needs no model. It reports these separately, and it never turns them into a grade:

- **Assignment facts used.** [`examples/facts.json`](../../examples/facts.json) lists 150 facts for 29 examples. Example 10 supplies no data, so it has none. A fact counts only inside a sentence in the writer's own words.
- **Figures with no source.** Each quantity must be in the assignment, in a cited source, or follow from a calculation nearby.
- **Quotations** that are not in the assignment or sources.
- **Arithmetic** that does not recompute.
- **Word limit.**

Number formats are compared by value: `34%`, `34 %`, `0,0494`, `4.800`, full-width digits and LaTeX.

Limits, stated plainly:

- The lists were written from the assignments. The author had already seen some earlier drafts of examples 01, 04, 14, 24 and 27, and the lists for 14, 25, 26 and 27 extend the Wave 112 list. Four entries for 07 and 22 were corrected before any draft of those two existed.
- It cannot tell a good argument from a bad one. Two swapped facts score full marks.
- Any figure can be "worked out" from enough others, so this check can miss an invented figure.

The old "rubric scoreboard" is now called **requirement keyword coverage**, because that is what it counts. The old names in code still work, and session logs carry both keys.

## Wave 112 drafts, measured again

These are saved drafts from the Wave 112 runs, one per cell, measured offline.

| Assignment | `v0.19.0` agent | Wave 112 agent | One plain call |
| --- | ---: | ---: | ---: |
| 14, essay (English) | 0 of 7 | 4 of 7 | 7 of 7 |
| 25, essay (Spanish) | 2 of 7 | 7 of 7 | 7 of 7 |
| 26, essay (Japanese) | 0 of 9 | 9 of 9 | 9 of 9 |
| 27, lab report (French) | 8 of 8 | 8 of 8 | 7 of 8 |
| **Total** | **10 of 31** | **28 of 31** | **30 of 31** |

The agent draft for 14 does state the three zoning figures, but in a sentence copied from the assignment without quotation marks. Wave 112 counted those, and this measurement does not. The plain call broke the word limit on 14 and 25. The agent kept it on both. One agent draft, 26, has a quotation that is not in its sources.

## Comparing modes

```console
homeworky eval --compare one,fast,agent,agent-review,equal-tokens --examples 14 --repeats 1 --writer-model qwen3.6:35b --num-ctx 8192 --think off
```

`equal-tokens` makes plain calls until they have written as much as the agent, then keeps the draft that agrees most with the others, preferring ones inside the word limit. It does not look at any measurement.

| Mode | Facts used | Words in limit | Calls | Output tokens | Seconds |
| --- | ---: | --- | ---: | ---: | ---: |
| One plain call | 7 of 7 | Yes | 1 | 605 | 64 |
| Fast path | 7 of 7 | Yes | 3 | 1,888 | 237 |
| Agent | 7 of 7 | Yes | 11 | 3,434 | 396 |
| Agent with review | 4 of 7 | Yes | 9 | 3,878 | 455 |
| Equal tokens | 7 of 7 | Yes | 6 | 3,855 | 385 |

No draft had an unsupported figure, a wrong equation or a quotation that was not in the sources. The reviewed draft lost three facts because it copied the zoning sentence from the assignment without quotation marks. The reviewer raised nothing about that.

**This is one assignment and one trial of each mode.** It shows that the command works and what each mode costs. It cannot rank them. More repeats are the next step, and a stopped run continues where it was.

## Reviewer

We planted one error at a time in hand-corrected drafts of five assignments in four languages: wrong figures, swapped facts, wrong arithmetic, a wrong conclusion, an altered quotation, and a removed section. A finding about the planted error is a catch. Anything else is a false alarm. Assignments 14 and 27 were used for development. Assignments 18, 25 and 26 were held out, and the new reviewer ran on them once, after the checks were committed.

| | Planted errors caught | False alarms | Clean drafts left alone |
| --- | ---: | ---: | ---: |
| Held out, old | 7 of 9 | 13 | 1 of 3 |
| Held out, new, first run | 6 of 9 | 0 | 3 of 3 |
| Held out, new, after the fix below | 7 of 9 | 0 | 3 of 3 |
| Development, new | 8 of 8 | 2 | 2 of 2 |
| Development, old, example 27 only | 3 of 4 | 4 | 0 of 1 |

- The old reviewer gave no usable review for two held-out drafts, one clean and one planted, and for the clean draft of 27. Those count as not caught and not left alone.
- Two of the 13 old false alarms said that a shortened draft missed the word limit, which was true. The rest were wrong or off the point, for example "No discrepancy found".
- **The fix.** The held-out run showed that our own check had dropped a right finding. It treated a quotation with one altered word as an exact copy of the assignment. The corrected row applies the fixed check to the same saved replies. It is not a second held-out test.
- Still missed: a swapped fare in 18, and a removed policy section in 26.
- The development set was used for two prompt versions and several check changes, so its row is optimistic. On an earlier prompt the reviewer missed the removed section in 14, because it read the assignment's words and took them for the draft's.
- Example 14 was not run again with the old reviewer. Wave 112 recorded 5 of 5 catches and two false alarms on a similar set.
- Each draft was reviewed once. Reviews took a median of 70 seconds (13 minutes for the held-out set).

What changed:

- The reviewer names the wrong value, the right value and the exact assignment text, then decides last whether the draft is wrong. Small models often change their mind while explaining.
- A program drops a finding when the "missing" text is there, the expected value does not follow from the cited text, the quoted calculation is right, or the explanation compares two numbers backwards. Every dropped finding is saved in `review.json` with the reason.
- Something missing is reported with its requirement, and the word limit is measured instead of judged.

## Worksheets

In auto mode a short worksheet went through research, planning, three drafting calls, refinement, two QA calls and polish.

| Worksheet | Before | After | Facts used after |
| --- | --- | --- | ---: |
| 04, algebra and genetics | 836 s, 13 calls | 90 s, 1 call | 5 of 5 |
| 24, geometry | stopped at 900 s after 11 calls, nothing delivered | 116 s, 1 call | 6 of 6 |

Before, worksheet 04 spent 271 seconds in QA, 169 in outlining, 145 in refinement, 111 in drafting, 89 in research and 49 in polish. In its QA notes the reviewer called a right answer "mathematically incorrect", then took it back.

A worksheet now gets one call when it has at most eight parts, fits in 1,200 tokens, and sets no length, citation style or headings for the whole. University work, essays and reports keep every stage. The draft is then checked by program. A skipped part, a wrong equation or a cut-off reply brings the QA call back. The handoff says that no second model read it.

We read both answers in full and found no errors. That is one run of each. An error in reasoning that leaves the arithmetic consistent would pass these checks, so the student still has to read the work.
