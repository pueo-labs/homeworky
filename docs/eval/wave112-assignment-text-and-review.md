# Wave 112: whole assignment text and independent review

Live local runs on January 1, 2027, at $0. They compare the released `v0.19.0` with the fixed build, and both with one plain call to the same model.

**Result:** the released agent mode used 10 of 29 facts from four assignments. The fixed build used all 29. One plain call used 27.

## The defect

Since `v0.9.0`, agent mode gave the writer a 1,400 character excerpt of the framing note. That note summarizes the assignment and leaves out embedded documents and tables. The model was asked to analyze Documents A, B and C without ever seeing them, and nothing told it they were missing.

In the released geography draft, Document A became "ridership rates average 23% higher" and Document B became a story about "City X" and "City Y". None of that is in the assignment. The Japanese draft said "according to the attached data" and gave no data.

## Facts used

A fact is a figure or phrase from the assignment that the task needs. The list was fixed before any fixed-build draft was read, and a script matched it.

| Assignment | Released | Fixed | One plain call |
| --- | ---: | ---: | ---: |
| 14, geography essay with three documents (English) | 1 of 6 | 6 of 6 | 6 of 6 |
| 25, history essay with two sources (Spanish) | 1 of 6 | 6 of 6 | 5 of 6 |
| 26, policy essay with a data table (Japanese) | 0 of 9 | 9 of 9 | 9 of 9 |
| 27, chemistry lab report (French) | 8 of 8 | 8 of 8 | 7 of 8 |
| **Total** | **10 of 29** | **29 of 29** | **27 of 29** |

The chemistry task repeats its figures in the task list, which the released version did pass on. That is why it scored well there.

Each run took 4 to 8 minutes in agent mode and 1 to 7 minutes as one call, on a busy laptop. Treat those times as rough.

### What this does not show

- **Agent mode is not proven better than one call.** Two facts out of 29 is too small a difference. Agent mode adds citations, checks and a word limit, and it costs about four times as long.
- Using a fact is not the same as writing a good essay. No person graded these drafts.
- Each case ran once, on one model family.
- Earlier [evaluation reports](wave91-srar-attach-and-cross-family-eval.md) that used agent mode were measured with this defect.

## A second defect: the missing last section

A development build finished three sections and then delivered two. At the end of a run, the harness restored an earlier snapshot because it had a better keyword score. That snapshot was taken before the counterargument was written. The released draft for assignment 14 lost its last section the same way.

Rollback now refuses any snapshot with fewer sections. The regression test fails without the change and passes with it.

## The keyword score can be gamed

The 0 to 100 scoreboard counts requirement keywords. An alphabetical list of the assignment's own words scored 100 on all five assignments tried. It still helps steer a draft, and it should not be read as quality.

## The independent reviewer

We took the correct one-call draft for assignment 14, planted one error at a time, and ran `homeworky review` on each.

| Draft | Caught | What the reviewer quoted |
| --- | --- | --- |
| 34% changed to 43% | Yes | The wrong figure, with the right one |
| 4,800 changed to 8,400 | Yes | The wrong figure, with the right one |
| $110 million changed to $11 million | Yes | The wrong figure, with the right one |
| Two zoning results swapped | Yes | The swapped sentence |
| Document C paragraphs removed | Yes | Both affected requirements marked not met |
| Nothing changed | Two false alarms | It called a figure missing that was in the next sentence |

It caught 5 of 5 and raised two false alarms on the clean draft. Reviews took 55 to 92 seconds. The final build gave the same result on a repeat, after two cases that first timed out on the busy laptop were run again. This is one assignment, and the writer and reviewer were the same model, so review stays off unless asked for.

### On real drafts it did not help

Two agent runs then used `--review`.

| Assignment | Findings | Correct findings | Repair | Result |
| --- | ---: | ---: | --- | --- |
| 14, geography | 3 | 0 | Tried, no fewer findings, original kept | Delivered in 9 minutes, 6 of 6 facts |
| 27, chemistry | 1 | 0 | Tried, findings unchanged | Stopped at a 15 minute limit, not delivered |

All four findings were false. One said a percent sign was missing when it was there. Another disputed the limiting reagent, which the draft had right. The rule that a repair must reduce the findings did its job and kept the good geography draft.

So the reviewer notices a real error when there is one, and it also invents problems when there is none. With this local model, treat its findings as things to look at. A different or stronger reviewer model has not been tested.

An earlier `--review` run failed because the reviewer repeated itself until the output limit. Its reply lists are now bounded, and an unreadable reply gets one retry.

## Worksheets

Three assignments also ran in the default `auto` mode, each with a 15 minute limit. Answers were checked by hand.

| Assignment | Answers | Delivered | Time |
| --- | --- | --- | ---: |
| 01, kindergarten counting, letters and sorting | All correct | Yes | 1 min |
| 04, grade 8 algebra, genetics and reading | All correct | Yes | 14 min |
| 24, grade 9 geometry with a proof | Correct in the saved draft | **No, stopped at the limit** | 15 min |

These runs showed three more problems:

- **Worksheet answers were cut wrongly, now fixed.** In `answers.json`, which fills Word and OpenDocument forms, the first kindergarten answer ran into the second and the third lost its last line. The worksheet's own date blank was also left empty.
- **Equations are not typeset.** The algebra and geometry drafts contain raw `$...$` math code. Tracked in [#76](https://github.com/pueo-labs/homeworky/issues/76).
- **The default mode is slow for a worksheet on this laptop.** Most of the time went to planning and checking, not to solving.

## Setup

| Item | Value |
| --- | --- |
| Model | `qwen3.6:35b` (35.5B mixture of experts, Q4_K_M) through Ollama 0.40.19 |
| Hardware | Laptop with an integrated Radeon 780M and 64 GB of memory |
| Agent runs | `--mode agent --num-ctx 8192 --think off` |
| One plain call | Same model, 8,192 context, temperature 0.3, the whole assignment, and one line giving level and language |
| Fixed build | Commit `ce77164` |

To repeat a row:

```console
homeworky intake --job t14 --profile me --file examples/14-grade9-ap-human-geo-dbq-urbanization-en.md
homeworky run t14 --mode agent --model qwen3.6:35b --local-url http://127.0.0.1:11434 --num-ctx 8192 --think off
homeworky review t14 --model qwen3.6:35b --local-url http://127.0.0.1:11434 --num-ctx 8192 --think off
```

Offline regression tests: `cargo test --locked -p homeworky --test wave112_independent_review`.
