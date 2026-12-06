# How expert tutors use a short session, and what that means for Quick lessons

Research for homeworky's Quick lessons feature. The question was how a good tutor would spend 2 to 15 minutes so a person actually gets the key concept, in the spirit of a focused brain dump rather than more homework.

Tags: [P] primary page or PDF opened this session. [S] secondary (news, summary, third-party review). [J] judgment. [U] not verified this session. Written 2026-12-06, about 8:21-8:24 AM PT. This is not a claim that Quick lessons is tutoring, and not a predicted learning gain.

## What this note is for

Quick lessons is a short, skippable part of the study guide. It is included by default and easy to ignore. It is not the core product (the core is the deliverable), not a high-dosage tutoring program, not a live Socratic dialogue, and not a required quiz. The research below is used to shape that short artifact: a focused dump of the key concept, done the way a good tutor would frame a brief session. Later design decisions, including optional Quiz me and the fun layer, are in [docs/design/quick-lessons.md](../design/quick-lessons.md).

## 1. Expert-tutor studies

### Lepper's INSPIRE work [P]

Opened: Mark R. Lepper and Maria Woolverton, "The Wisdom of Practice: Lessons Learned from the Study of Highly Effective Tutors," in Joshua Aronson (ed.), *Improving Academic Achievement*, Academic Press, 2002. Copy read from https://pdf.stafforini.com/lepper-2002-wisdom-practice-lessons.pdf on 2026-12-06.

The studies compared more and less effective tutors helping elementary school students (first through sixth grade) with elementary mathematics, from basic addition through fractions and multistage word problems. The 2002 chapter summarizes the INSPIRE model (Intelligent, Nurturant, Socratic, Progressive, Indirect, Reflective, Encouraging), earlier described in Lepper, Drake, and O'Donnell-Johnson (1997).

Findings that matter for a short session:

- Expert tutors have subject-specific pedagogical knowledge: they know which problems will be hard, and "what types of errors are most likely."
- They prefer a Socratic style with remedial students: "more than 90% of the remarks that our best tutors make are likely to be in the form of questions."
- "Hints, not answers": they "seek to avoid directly giving students answers" and will offer "five or six hints in succession" if needed.
- They treat "productive" errors (useful for revealing a misconception) differently from errors that will lead the student astray.
- They ask students to reflect on the solution, not only to produce it.

Limit: this is live, interactive tutoring of elementary math, not a 2-minute written note. The 90-percent-questions pattern cannot be copied into a skippable brain dump without turning it into extra work. What transfers is the focus on the key concept, the usual slip, and a chance to self-explain, not a required interrogation.

### Chi on tutoring dialogue and self-explanation [P]

Opened: Michelene T. H. Chi, "Constructing Self-Explanations and Scaffolded Explanations in Tutoring," *Applied Cognitive Psychology* 10, S33-S49 (1996), https://education.asu.edu/sites/g/files/litvpz656/files/lcl/selfex96_3.pdf

And: Chi, Siler, Jeong, Yamauchi, and Hausmann, "Learning from human tutoring," *Cognitive Science* 25, 471-533 (2001), https://education.asu.edu/sites/g/files/litvpz656/files/lcl/image3_2.pdf

Chi (1996) describes a five-step "tutoring frame" (adapted from Graesser, Person, and Magliano, 1995): initiating question, student answer, feedback, scaffolding over several turns, then a check of understanding. Tutor moves that only ask, give feedback, or gauge comprehension may teach a "template of solution procedures" but "may not lead to deep understanding." Deep learning is tied to the tutee's self-explaining, prompted or scaffolded by the tutor.

Chi et al. (2001) compared tutor-centered, student-centered, and interactive accounts of why tutoring works. In a second study, "tutors were suppressed from giving explanations and feedback" and were "encouraged to prompt the students." "Surprisingly, students learned just as effectively even when tutors were suppressed from giving explanations and feedback." The authors attribute that to more scaffolding and to students taking more control, including by reading more.

Limit: again, this is interactive tutoring (here, often physics/mechanics). A written Quick lessons page cannot run a 5-to-10-turn scaffold. What transfers is one optional self-explain or check, not a required dialogue. The 2001 result also warns against treating a long tutor explanation as the active ingredient.

### Bloom's 2-sigma claim, and later critiques [P]

Opened: Benjamin S. Bloom, "The Search for Methods of Group Instruction as Effective as One-to-One Tutoring," *Educational Leadership*, May 1984, https://files.ascd.org/staticfiles/ascd/pdf/journals/ed_lead/el_198405_bloom.pdf

The canonical bibliographic form is Bloom, "The 2 Sigma Problem," *Educational Researcher* 13(6), 4-16 (June-July 1984). A JSTOR citation page was opened (https://web.mit.edu/5.95/www/readings/bloom-two-sigma.pdf); the full *Educational Researcher* PDF was not obtained this session. Quotes below are from the *Educational Leadership* text that was read.

Bloom asked whether group instruction could reach "levels of achievement that can, at present, be reached only under good tutoring conditions." In that text, "the average tutored student outperformed 98 percent of the students in the control class," with mastery learning about one standard deviation above the control average (above 84 percent of the control class).

Opened: Paul T. von Hippel, "Two-Sigma Tutoring: Separating Science Fiction from Science Fact," *Education Next* 24(2), 22-31, last updated March 7, 2024, https://www.educationnext.org/two-sigma-tutoring-separating-science-fiction-from-science-fact/

Von Hippel retraces Bloom's sources (Anania 1983 and Burke 1983 dissertations): small randomized studies of 4th, 5th, and 8th graders on narrow, unfamiliar topics over three weeks, with extra testing, feedback, and retesting in the tutored condition. Those studies did show about two standard deviations on those narrow post-tests. He argues this has not been shown on broad standardized tests, and that tutoring plus mastery testing and feedback is not "just tutoring."

He reports that Cohen, Kulik, and Kulik (1982) found an average tutoring effect of about 0.33 SD, and that Nickow, Oreopoulos, and Quan (2020) found 0.37 SD, "far from two sigmas." "Among 96 tutoring studies the authors reviewed, none produced a two-sigma effect." Those 96-study counts were not re-opened one by one this session; they are von Hippel's report of those meta-analyses [P for von Hippel's article; the underlying 1982 meta-analysis PDF was not opened].

Implication for homeworky: do not claim a two-sigma effect, or that Quick lessons will match one-on-one human tutoring.

### J-PAL / NBER high-dosage tutoring [P]

Opened: Andre Nickow, Philip Oreopoulos, and Vincent Quan, "The Impressive Effects of Tutoring on PreK-12 Learning," NBER Working Paper 27476 (2020), https://www.nber.org/papers/w27476 and https://www.nber.org/system/files/working_papers/w27476/w27476.pdf

Pooled effect size estimate: 0.37 SD. Stronger on average for teacher and paraprofessional tutors than for volunteers or parents; stronger in earlier grades; reading relatively stronger in earlier grades, math in later grades; during-school programs tend to outperform after-school ones. The paper itself cites Bloom's "roughly two standard deviations" as the famous earlier claim, then presents the much smaller pooled experimental estimate.

Opened: J-PAL North America evidence review, "The Transformative Potential of Tutoring for PreK-12 Learning Outcomes: Lessons from Randomized Evaluations" (2020), via https://www.povertyactionlab.org/case-study/tutoring-accelerate-learning (page dated January 2022) and the review PDF. The review translates 0.37 SD as moving a student from the 50th percentile to nearly the 66th. On dosage: "tutoring programs that provide three sessions per week generate an effect size of 0.37 standard deviations." A fourth or fifth session per week is reported as 0.28 SD in that review.

These are repeated, often 30-to-45-minute, human tutoring programs. Quick lessons is a 2- or 15-minute artifact that comes with a draft. The 0.37 SD figure does not transfer to it. What transfers is more modest: short, focused help on a key idea can be part of learning, but it is not high-dosage tutoring.

A 2024 NBER paper on technology-assisted high-dosage tutoring (Bhatt, Guryan, Khan, et al., w32510) was identified in search but not opened this session [U].

## 2. Cognitive science that applies to a short session

### Worked examples and fading [P]

Opened: "The Guidance Fading Effect," Chapter 13 of a Cognitive Load Theory volume, copy at https://cogscisci.wordpress.com/wp-content/uploads/2019/08/sweller-guidance-fading.pdf (the copy itself does not print a title-page author on the first page; it cites Renkl and Atkinson, 2003, and related work). [P] for the chapter text; bibliographic identity of the volume is not fully confirmed from a title page [U].

For novices, worked examples are an efficient form of instruction (the worked-example effect). As expertise grows, full examples can become less useful or even harmful (expertise reversal). Fading: start with a complete worked example, omit one step, then more steps, until only a problem statement remains (Renkl and Atkinson, 2003, as quoted in the chapter). "The gradual reduction of instructional guidance as levels of learner expertise increase has proved to be a more effective instructional procedure than abrupt switches from worked examples to problems."

For Quick lessons: the 2-minute size should include a short, complete example or instance, not a bare slogan. The 15-minute size can add a slightly faded or near-transfer check. Neither size should dump a long problem set.

### Retrieval practice, self-explanation, and "why" questions [P]

Opened: Henry L. Roediger III and Mary A. Pyc, "Inexpensive techniques to improve education: Applying cognitive psychology to enhance educational practice," *Journal of Applied Research in Memory and Cognition* 1 (2012) 242-248, https://www1.wellesley.edu/sites/default/files/assets/departments/pltc/files/faculty/roediger_pyc_2012_inexpensive_techniques_to_improve_education.pdf

The article groups useful techniques including spacing/interleaving, retrieval practice (practice tests as study), and "explanatory questioning (elaborative interrogation and self-explanation)." It states that each "can be applied to most subject matters from kindergarten to higher education." Retrieval practice is a "desirable difficulty": it can look worse immediately than cramming, but supports longer-term learning. Self-explanation is described as students monitoring learning and describing, to themselves, what is new and what they already know.

Implication: one optional self-explain or check is worth including. A required quiz, streak, or extra assignment is not. The check should ask the person to retrieve or say why, not to complete more homework.

### Misconception-first, dual coding, Feynman, concept maps

Expert tutors in Lepper's work already target likely errors and productive misconceptions [P, section 1]. A dedicated "misconception-first" experimental literature (for example, erroneous-example studies in computer tutoring) was not opened this session [U]. The design still uses the usual slip as a first-class line in each lesson, grounded in the tutor studies above [J].

Dual coding (Paivio; Clark and Paivio 1991) and concept-map work (Novak and later meta-analyses) were not opened in primary form this session [U]. Informal Feynman-style advice (explain the idea simply, find the gap) was also not traced to a controlled study this session [U]. They are noted only as cousins of "keep the dump short and concrete, and ask the person to say it back." Quick lessons should not depend on a new diagram library or a formal concept-map tool.

### Cognitive load

The Harvard AI-tutor paper and the fading chapter both treat cognitive load as a reason to be brief and structured [P]. A 2-minute dump should carry one to three ideas, a few lines each, not the whole guide. The full study guide remains for later.

## 3. Subject specifics [J, grounded in the sources above]

Most of the expert-tutor and worked-example evidence is from mathematics and physical science. Writing and literature tutoring were not covered by the Lepper sample or the Chi protocols opened here. The subject shapes below are design judgments that reuse the same tutor pattern.

- **Math.** One big idea. The usual slip. A short worked example. In the 15-minute size, one optional near-transfer problem (same idea, slightly new numbers or framing). This follows worked examples plus Lepper's "likely errors."
- **Essays.** The key concept is how the argument works: the thesis or claim, and the structure that supports it. A "worked example" is a tight walk-through of that structure, not a second essay. The usual slip might be a missing claim, a hidden assumption, or evidence that does not support the thesis.
- **Books.** The key concept is a theme (or the main tension), shown in a key passage. The usual slip is a plot-only reading, or a theme too broad to be in the text. The passage is the worked example.

## 4. Adapting by level

Lepper's tutors were studied with first-through-sixth-grade mathematics [P]. The J-PAL/NBER evidence is stronger in earlier grades, with a smaller but still positive set of secondary programs [P]. Roediger and Pyc say their techniques can apply from kindergarten through higher education [P]. There is no opened experimental literature here on 2-minute tutoring artifacts for first grade through a fifth-year PhD [U].

What homeworky can do is pitch the same tutor pattern to the bound profile [J]:

- Early grades: one concrete idea, short sentences, a tiny example, almost no jargon.
- Secondary: the concept, the usual slip, a worked example the student could retell.
- Undergraduate and PhD: the crux, the standard objection or misconception, a tight instance. Still short. Still skippable.

The profile, not a separate product, is what scales.

## 5. Recent AI-tutor evidence (2025-2026)

### Harvard physics AI-tutor RCT, still current [P]

Opened: Greg Kestin, Kelly Miller, Anna Klales, Timothy Milbourne, and Gregorio Ponti, "AI tutoring outperforms in-class active learning: an RCT introducing a novel research-based design in an authentic educational setting," *Scientific Reports*, published 3 June 2025, https://www.nature.com/articles/s41598-025-97652-6

This is a randomized crossover study in Harvard's Physical Sciences 2 in Fall 2023. Of 233 enrolled students, 194 were eligible (consent, both conditions, all pre- and post-tests). The comparison was a custom AI tutor versus an in-class active-learning lesson on the same content. Median post-score was 4.5 (AI, N=142) versus 3.5 (in-class, N=174) against a combined pre-test median of 2.75. The authors say median learning gains in the AI group were "over double" those of the in-class group (Mann-Whitney z = -5.6, p < 10^-8). A linear regression suggested an effect size of 0.63, which they call an underestimate because of a ceiling effect; a quantile regression gave a range of 0.73 to 1.3 standard deviations. Median time on the AI tutor was 49 minutes, versus an assumed 60 minutes of learning in the 75-minute class period. Students also rated engagement and motivation higher in the AI condition.

Design, as stated in the paper (not from news write-ups): unguided chatbots "let students complete assignments without engaging in critical thinking" and "are generally designed to be helpful, not to promote learning." The custom tutor used a system prompt aimed at active engagement, managing cognitive load, and a growth mindset; it guided students sequentially through each part of each problem; and it was "enriched ... with comprehensive, step-by-step answers" so the model would stay accurate, rather than relying on GPT-4 alone to generate solutions. The authors contrast this with unguided ChatGPT use, citing work in which unstructured AI use showed limited reflection or poorer performance.

The RCT is still the published version as of this session. It is one course, at one university, with instructor-written keys and a custom platform, compared with a strong active-learning control, not with "no teaching." Those limits matter. It does not measure a 2-minute static study-guide feature.

News pages: the Harvard Gazette (2024-09), https://news.harvard.edu/gazette/story/2024/09/professor-tailored-ai-tutor-to-physics-course-engagement-doubled/, describes research-based prompt engineering and scaffolding [S]. A later Gazette piece (2025-10), https://news.harvard.edu/gazette/story/2025/10/what-if-ai-could-help-students-learn-not-just-do-assignments-for-them/, quotes Kestin that unguided "use it for homework" can lead students to do worse because "they’re using the AI to think for them," and that AI should "help students by giving hints or visual representations of concepts" [S]. Some secondary write-ups call the tutor "Socratic." That word does not appear in the *Scientific Reports* text opened this session. Treat "Socratic hints" as a news framing unless the supplement (not opened) says otherwise [U].

### Answer-giving versus prompting thought

The reliable point from the RCT and the 2025 interview is that unguided answer-giving can bypass thinking, and that a structured tutor which prompts engagement can do better in that setting [P]/[S]. A 2026 ACM SIGCSE poster, "To Tell or to Ask? Comparing the Effects of Targeted vs. Socratic AI Hints" (https://dl.acm.org/doi/10.1145/3770761.3777327), appeared in search results with mixed third-party summaries; the paper was not opened this session [U]. Do not treat "Socratic is always better" as settled.

Implication for Quick lessons: this feature should teach the key concept, not complete the assignment, and not require a chatbot session. Give the concept clearly (it is a brain dump). Invite an optional self-explain or check. Do not hide the idea behind a forced hint chain, and do not add homework.

## 6. What changes for homeworky [J]

These are design choices, grounded in the sources above. They are not experimental results about homeworky.

1. **Keep Quick lessons a small, default part of the study guide**, not a tutoring program or a new wave. High-dosage effect sizes do not apply. Never claim two-sigma results.
2. **Treat it as a focused brain dump of the key concept**, in a tutor's shape, not as a second assignment. The person can skip it. No required quizzes, streaks, or extra work. That stays consistent with the Why section (learn if you want to) and with the AGENTS.md invariant that the output is a draft for a person to review, never presented as finished work.
3. **Use one tutor-style pattern per lesson:** the one key concept, why it matters, the usual misconception or slip, a worked example or instance, and one optional self-explain or check.
4. **Keep exactly two sizes.** Two minutes: two or three headline lessons, each with the concept, why it matters, the usual slip, and a short worked example or instance (a couple of lines, not just one), inside a roughly 200-280 word listening budget, to read or hear aloud. Fifteen minutes: those lessons plus a short why or how, including a worked example and one or two optional checks, tailored to the work (math, essay, book). Optional check answers use click-to-show; for read-aloud, the question, a short pause, then the answer. The 15-minute size may fade one step or offer a near-transfer check; it still must not become a problem set.
5. **Give the concept; do not withhold it.** Live expert tutors often hint rather than tell. A skippable 2-minute note cannot do that without adding work or hiding the idea. The adaptation is: state the concept clearly, show the slip and an example, then offer an optional "say it back" or near-transfer check. That is closer to Chi's self-explanation finding than to a required Socratic drill.
6. **Pitch to the profile**, from early grades through PhD, using the same pattern in simpler or tighter language. Do not build a separate product per level.
7. **Do not turn Quick lessons into an unguided answer-bot.** The finished deliverable is still a draft. Quick lessons exist so the person can get the key concept quickly if they want to, not so homeworky can take the test for them.
8. **Optional Quiz me is retrieval practice, not required work.** If the user asks, a 20-or-more-question quiz from that job's materials can be offered after the deliverable, with feedback that explains why (a source, or a labeled tutor judgment). That follows retrieval practice in Roediger and Pyc (2012) `[P]` above, and the note's own line that a required quiz is not part of Quick lessons. It is not a claim of measured learning gains. Details are in the [design](../design/quick-lessons.md).

## Limits

- The *Educational Researcher* text of Bloom (1984) was not read in full; the *Educational Leadership* text was.
- The 1997 Lepper, Drake, and O'Donnell-Johnson paper was not opened; the 2002 chapter was.
- The INSPIRE one-page UBC handout did not download this session.
- Paivio/dual-coding, Novak concept maps, Feynman-method primary texts, erroneous-example tutoring papers, NBER w32510, and the 2026 "To Tell or to Ask?" poster were not opened.
- No first-grade or PhD tutoring RCT on a 2-minute artifact was found and opened.
- No model was called. No tutoring session was observed.
