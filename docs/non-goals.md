# Non-goals and boundaries

These are decisions, not gaps. Changing one needs the owner's say.

## Privacy

- No telemetry, analytics, crash reporting, update pings, or phone-home of any kind in homeworky itself.
- No hosted service, account system, or homeworky-operated server. It is a local program. A self-hostable local web app, if one is built later, still runs on the user's machine and is not a hosted service.
- Assignment text, drafts, rubrics, scores, and the user profile stay on disk under the user's control. They leave the machine only to a route the user enabled, for the call that needs them. The profile itself is never uploaded as a file.
- When homeworky starts another tool, it passes that tool's documented telemetry opt-out in the child environment where one exists. It never edits the user's own tool configuration to do so. See [research note](research/2026-12-05-platforms-and-quota.md).

## Credentials

- It never reads, copies, stores, proxies, or forwards a subscription login token or session cookie. It runs the official, unmodified command-line tools and lets them use their own sign-in. The vendor policy that drives this is quoted in the [research note](research/2026-12-05-platforms-and-quota.md).
- API keys are used only from the environment or from a key the user names, only when the user enabled that route, and never written to a run directory or a receipt.

## Money

- No silent paid fallback. A metered route needs an explicit cap, per run and per week, set by the user. Unknown pricing blocks the route.
- No promise of an absolute cap that a provider cannot enforce.

## Scope

- Not a detector evader. Avoiding common stock phrasing, and aiming for level-matched natural prose, is an editorial bar, not a detection result. homeworky does not run AI detectors, does not optimize against them, and does not claim a document is undetectable or that it will pass or fail a detector.
- Not a mark remover. Anything about hidden marks in text belongs to retonr, which states its own position. homeworky adds no marks of its own.
- Not a voice engine. Writing-style profiles and the wording pass belong to retonr. homeworky's profile is name, level, language, locale, culture, and course context, not a style corpus.
- Not a grader of record. A rubric score is a proxy used to choose between drafts. It is not a predicted grade.
- Not a citation or fact oracle. It flags claims and sources a person must verify.
- Not a replacement for the person. The output is a draft to consider.
- No legal advice, and no claim that any use is allowed anywhere. Users follow their institution's rules.
- Not a general agent framework or coding orchestrator. For that kind of work see the sibling project devvy.
- Not a webview or Electron app. The first-party GUI is pure native Rust (Slint 1.19.1 selected after the Wave 10 spike; see [GUI spike](research/gui-spike.md)).
- No automatic reroute after a vendor refusal or policy block, and no rewriting of a prompt to disguise the task or avoid a classifier.
