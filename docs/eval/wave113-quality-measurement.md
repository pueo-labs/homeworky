# Wave 113: measuring drafts, fewer false alarms, faster worksheets

Live local runs on January 1, 2027, at $0, with `qwen3.6:35b`, an 8K window and thinking off. The laptop was busy with other work, so treat every time as rough. Samples are small. Some checks were changed after a later code review. Each section says which numbers belong to the earlier checks. No person graded any draft.

**Results**

- A new measurement credits a sorted word list or a copy of the assignment with at most a quarter of the facts in its own words, on all 29 examples that supply facts. The old keyword score gave a word list 100 on the five assignments tried.
- Reviewer, on drafts held out until the end, with the checks of that day: false alarms went from 13 to 0. Catches went from 7 of 9 to 6 of 9 on the first run, and to 7 of 9 after one fix that the run exposed. The checks are more careful about dropping findings now, and the current ones have not been measured.
- A short worksheet took 90 seconds instead of 14 minutes, with every answer right. The second worksheet measured contains a proof, and proofs now keep every stage.
- No mode is shown to be best, neither by facts nor by a blind reading of 30 drafts.
- Answers that stop at the output limit are now continued, or marked as unfinished. Before, two fast drafts were delivered without an end and without a warning.

## What is measured

`homeworky eval --score draft.md --example 14` needs no model. It reports these separately, and it never turns them into a grade:

- **Assignment facts present.** [`examples/facts.json`](../../examples/facts.json) lists 150 facts for 29 examples. Example 10 supplies no data, so it has none. A second number says how many of them stand only in text copied from the assignment, quoted or not. A sentence counts as copied when more than half of it is.
- **Figures with no source.** Each quantity must be in the assignment, in a cited source, or follow from a calculation nearby.
- **Quotations** that are not in the assignment or sources.
- **Arithmetic** that does not recompute.
- **Word limit.**

Numbers are compared by value: `34%`, `34 %`, `0,0494`, `4.800`, `4,94 × 10^-2`, full-width digits and LaTeX. Numbers written in words count in English, Spanish, French, German, Japanese and Korean. Ordinals and fractions in words do not.

A figure also counts as supported when it is the result of a calculation the assignment writes out, a sum or average of one of its table columns, or another figure in a different unit.

Limits, stated plainly:

- The lists were written from the assignments. The author had already seen some earlier drafts of examples 01, 04, 14, 24 and 27, and the lists for 14, 25, 26 and 27 extend the Wave 112 list. Four entries for 07 and 22 were corrected before any draft of those two existed.
- It cannot tell a good argument from a bad one. Two swapped facts score full marks, so a draft with swapped facts can outrank an honest paraphrase that leaves one fact out.
- Filler sentences that hold the facts score full marks too.
- A paraphrase can miss a fact because it uses a word the list does not know. The list for 25 first required the documents' own phrases and was widened after the runs.
- Only the first 2,000 numbers of a draft are traced. The report says how many were left out.
- It does not see that a draft stops before its end, or repeats or loses a passage. Comparisons show cut-off drafts in a column of their own.
- A calculation that goes on in the next line is not followed. In a right answer to 04, two steps (`= -48 + 5` and `= -43`) were listed as not supported.
- Any figure can be "worked out" from enough others, so this check can miss an invented figure.

The old "rubric scoreboard" is now called **requirement keyword coverage**, because that is what it counts. The old names in code still work, and session logs carry both keys.

## Wave 112 drafts, measured again

These are saved drafts from the Wave 112 runs, one per cell, measured offline.

| Assignment | `v0.19.0` agent | Wave 112 agent | One plain call |
| --- | ---: | ---: | ---: |
| 14, essay (English) | 0 of 7 | 7 of 7, 6 only copied | 7 of 7 |
| 25, essay (Spanish) | 3 of 7 | 7 of 7, 4 only copied | 7 of 7, 1 only copied |
| 26, essay (Japanese) | 0 of 9 | 9 of 9, 2 only copied | 9 of 9, 2 only copied |
| 27, lab report (French) | 8 of 8 | 8 of 8 | 7 of 8 |
| **Total** | **11 of 31** | **31 of 31, 12 only copied** | **30 of 31, 3 only copied** |

"Only copied" means that the fact stands only in text taken from the assignment, which includes proper quotations. The plain call broke the word limit on 14 and 25. The agent kept it on both. One agent draft, 26, has a quotation that is not in its sources.

## Comparing modes

```console
homeworky eval --compare one,fast,agent,agent-review,equal-tokens --examples 14 --repeats 1 --writer-model qwen3.6:35b --num-ctx 8192 --think off
```

`equal-tokens` makes plain calls until they have written as much as the agent, then keeps the draft that agrees most with the others, preferring ones inside the word limit. It does not look at any measurement.

| Mode | Facts present | Words in limit | Calls | Output tokens | Seconds |
| --- | ---: | --- | ---: | ---: | ---: |
| One plain call | 7 of 7 | Yes | 1 | 605 | 64 |
| Fast path | 7 of 7 | Yes | 3 | 1,888 | 237 |
| Agent | 7 of 7 | Yes | 11 | 3,434 | 396 |
| Agent with review | 7 of 7 | Yes | 9 | 3,878 | 455 |
| Equal tokens | 7 of 7 | Yes | 6 | 3,855 | 385 |

No draft had an unsupported figure, a wrong equation or a quotation that was not in the sources. No draft lost a fact. The reviewed draft copied the zoning sentence, with its three figures, from the assignment without quotation marks, and the reviewer raised nothing about that. These drafts were deleted before the number of copied facts was reported on its own, so the table does not show it.

**This is one assignment and one trial of each mode.** It shows that the command works and what each mode costs. It cannot rank them. More repeats are the next step, and a stopped run continues where it was.

## Five assignments, two drafts each

Examples 14, 18, 25, 26 and 27 with one plain call, the fast path and the agent: 30 drafts, same local model, measured again with the current checks.

| Mode | Drafts | Cut off | Facts present | Only in copied text | Unsupported figures | Words in limit | Output tokens | Seconds |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| One plain call | 10 | 2 | 69 of 74 | 8 | 0 | 2 of 6 | 9,411 | 980 |
| Fast path | 10 | 2 | 69 of 74 | 22 | 1 | 5 of 6 | 18,193 | 1,925 |
| Agent | 10 | 0 | 71 of 74 | 20 | 0 | 5 of 6 | 26,943 | 3,372 |

No draft had a wrong equation or a quotation that is not in the sources. Facts present in each draft:

| Assignment | One plain call | Fast path | Agent |
| --- | ---: | ---: | ---: |
| 14, of 7 | 7, 7 | 7, 7 | 7, 7 |
| 18, of 6 | 5, 6 | 6, 6 | 6, 3 |
| 25, of 7 | 7, 7 | 7, 7 | 7, 7 |
| 26, of 9 | 7, 7 | 7, 8 | 9, 9 |
| 27, of 8 | 8, 8 (both cut off) | 7, 7 (both cut off) | 8, 8 |

"Cut off" counts drafts that stopped at the output limit. **All four plain and fast drafts of 27 were cut off**, yet they hold 7 or 8 of the 8 listed facts. The fact list does not see a missing end. The plain call was stopped by a cap of 1,800 tokens in the test itself, which was unfair to it. The fast path was stopped by its own cap of 1,200 tokens and gave no warning.

Both are fixed. A cut-off answer is now continued, at most twice. If it still has no end, the draft and the handoff say so. The plain call now gets as much room as the fast path. The table shows the drafts from before the fix.

After the fix, example 27 was run again with two drafts for each of the two modes, and worksheet 04 once:

| Example and mode | Drafts | Cut off | Facts present | Output tokens | Seconds |
| --- | ---: | ---: | ---: | --- | --- |
| 27, one plain call | 2 | 0 | 8, 8 of 8 | 2,014 and 2,255 | 169 and 195 |
| 27, fast path | 2 | 0 | 8, 8 of 8 | 2,199 and 2,279 | 228 and 231 |
| 04, auto (one call) | 1 | 0 | 5 of 5 | 1,001 | 96 |

All five drafts have their end, because the larger room was enough. No live draft needed a continuation, so that part is tested only with scripted replies. These five drafts are not part of the blind reading below.

## Blind reading of the same drafts

Fact counts do not judge a draft, so all 30 were also read. Headers, titles and source tags were removed and the modes were shuffled for each assignment. The reader was one hosted model from a different family than the writer. No person read them. It scored how useful each draft is to the student, from 0 to 10, in two full passes, and the mean is shown. The passes differed by at most 0.5, but the reader says that the second was not truly independent.

| Assignment | One plain call | Fast path | Agent |
| --- | ---: | ---: | ---: |
| 14, essay (English) | 6.75, 6.0 | 7.0, 7.25 | 7.0, 6.0 |
| 18, policy brief (English) | 6.0, 4.5 | 7.0, 7.25 | 3.5, 4.25 |
| 25, essay (Spanish) | 6.5, 6.0 | 6.0, 8.0 | 4.25, 6.25 |
| 26, essay (Japanese) | 5.75, 7.25 | 7.0, 5.5 | 6.75, 7.75 |
| 27, lab report (French) | 4.75, 6.75 (both cut off) | 4.0, 3.5 (both cut off) | 9.0, 8.0 |
| **Mean** | **6.03** | **6.25** | **6.28** |
| **Mean without 27** | **6.09** | **6.88** | **5.72** |

- **No mode is shown to be best.** Five assignments with two drafts each are too few, and the order changes when 27 is left out.
- Agent drafts kept the word limit more often than plain calls, and were the only complete ones on 27.
- Agent drafts were the worst on 18. Revision had duplicated or deleted required text there.
- The fact counts are not a safe sign of that. The lowest scored draft of all those with an end, an agent draft of 18, has all six facts. The other agent draft of 18 has three.

## Reviewer

**These numbers belong to the first version of the checks.** That version could drop a true finding, for example one that said "the census figure of 34% is correct" about a draft with 43%. The checks were changed afterwards. The saved replies had been deleted by then, so they could not be checked again, and the current checks have no measured result. Expect more false alarms than the table shows, because a doubtful finding is now shown instead of dropped.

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
- A program drops a finding only when it is provably wrong: it quotes nothing in the draft, the two values are the same, the draft already says what is expected, the "missing" figures stand in a sentence of the draft, the calculation is the one asked for and is right, or the length is within the limit. It also drops a finding when the reviewer concludes that the draft is right.
- Any other finding that a program cannot back stays, marked as unconfirmed.
- The handoff says how many findings were dropped. They are in `review.json` with the reason for each.
- Something missing is reported with its requirement, and the word limit is measured instead of judged.

## Worksheets

In auto mode a short worksheet went through research, planning, three drafting calls, refinement, two QA calls and polish.

| Worksheet | Before | One call | Facts present after |
| --- | --- | --- | ---: |
| 04, algebra and genetics | 836 s, 13 calls | 90 s, 1 call | 5 of 5 |
| 24, geometry | stopped at 900 s after 11 calls, nothing delivered | 116 s, 1 call | 6 of 6 |

Before, worksheet 04 spent 271 seconds in QA, 169 in outlining, 145 in refinement, 111 in drafting, 89 in research and 49 in polish. In its QA notes the reviewer called a right answer "mathematically incorrect", then took it back.

Worksheet 24 contains a geometric proof. Proofs do not take this worksheet path, so its row shows only what one call did. See [the default path](#the-default-path) for what they get now.

A worksheet now gets one call only when all of this is recognized:

- a school level from kindergarten to grade 12, in the profile and wherever the assignment states a level;
- one of the six languages above;
- at most eight parts and 1,200 tokens, with no length, citation style or headings for the whole;
- a short answer in every part: compute, fill in, choose, match, list, one to three sentences, or a stated length of at most 120 words.

Everything else does not count as a short worksheet: an unknown or missing level, another language, a proof, and any part that asks for connected writing or an open explanation. Of the 30 examples, 01, 02, 03, 04, 11, 13, 21 and 22 qualify. The recognition uses word lists, so some real worksheets are not recognized.

The draft is then checked by program. A part with no answer, a wrong equation or a cut-off reply brings the QA call back. So does a judge model other than the writer. `--review` adds the independent review. Without either, the handoff says that no second model read the answers.

We read both answers in full and found no errors. That is one run of each. An error in reasoning that leaves the arithmetic consistent would pass these checks, so the student still has to read the work.

## The default path

`--mode auto` used to send most essays and reports through every stage. We ran it on examples 18 (policy brief), 25 (history essay in Spanish) and 27 (chemistry report in French), twice each, with the same local model and settings as above. An AI reader then scored 18 anonymous drafts from 0 to 10 without knowing how they were made.

| Way of writing | Blind scores (18, 25, 27) | Mean | Essays within the word limit | Seconds per draft |
| --- | --- | ---: | ---: | ---: |
| auto, every stage | 4.5, 4.0; 4.5, 5.25; 3.75, 6.75 | 4.8 | 1 of 4 | 549 to 754 |
| one plain call | 6.5, 4.25; 6.5, 7.0; 9.0, 8.5 | 7.0 | 1 of 4 | 74 to 195 |
| fast, one draft and its checks | 7.0, 8.0; 7.0, 8.25; 7.75, 7.75 | 7.6 | 4 of 4 | 145 to 231 |

So auto now writes one direct draft when the work has no supplied readings, has at most 15 tasks, and asks for at most 1,000 words, 3 pages or 2,000 Chinese, Japanese or Korean characters in total. With no stated length, a long form such as a thesis or a literature review still gets every stage. So does work with a length for each part, such as "three responses of 300 words", and a pair of models with a saved stage policy. Everything else keeps every stage too, and `--mode classic` always runs them.

A program reads the length. When it is unsure it treats the work as long, which costs time and not content. For example, a long article mentioned as reading can trigger the long path.

Limits of this evidence:

- Three assignments, two drafts each, one local model and one AI reader. No teacher or student scored them.
- The gap between auto and the other two is large. The gap between fast and one plain call is small and may be chance.
- The plain and fast drafts of 27 come from a later run than the others, after the fix for cut-off answers.
- Work of 650 to 1,000 words, proofs, and hosted models were not compared. The limit of 1,000 words is a judgment, not a measurement.
- Both fast drafts of 27 ended with a textbook reference that was not in the assignment. The reader doubted it. Check every reference.
