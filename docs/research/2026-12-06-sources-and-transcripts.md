# Sources: Nemalo, course books, and video transcripts

Read 2026-12-06 (Pacific time). Tags are defined in [README](README.md). No new crate or tool is added in this change. homeworky should stay local and opt-in for every source below.

## Nemalo

`pueo-labs/nemalo` does not exist. The project is public at [blisspixel/nemalo](https://github.com/blisspixel/nemalo), Apache-2.0, default branch `main`, head `dc6d343` when read. Its own words: "Nemalo is an open-source, local-first library and discovery system for books, ebooks and audiobooks." Built in Go, with CLI, TUI, JSON, and MCP interfaces. "No telemetry or required AI service." "Textbook providers remain later work." `[V]` README, read 2026-12-06.

Finding and opening a book, as documented:

- Discover: `nemalo search "title" --source gutenberg --catalog ...` (and other sources). `nemalo evaluate` inspects a catalog item and its files.
- Acquire and import stay in Nemalo: `nemalo acquire`, `nemalo library import`. A catalog hit is not a promise of a downloadable file. Gutenberg acquire and evaluate-with-files are CLI and TUI only, not MCP tools. `[V]` README and `docs/AGENT-INTEGRATION.md`.
- Read bounded, source-bound text from a library the user already has: `nemalo content read /path/library --root /path/library --asset sha256:HASH --unit N --max-bytes 4096 --json`, plus `content units`, `content locate`, and `content search` for whole words in EPUB and PDF text. Coverage gaps are reported. `[V]` `docs/CONTENT-ACCESS.md` and the README.
- MCP: `nemalo mcp serve --transport stdio --scope /path/to/library`. Read-only content tools include `content_read`, `content_search`, `content_locate`, and `catalog_search` / `catalog_evaluate` unless the server is started with `--no-network` or config `"network": false`. `[V]` `docs/AGENT-INTEGRATION.md`.

Implication for homeworky: treat Nemalo as an optional, user-installed local book finder and library. Call its official CLI or MCP. Do not reimplement discovery or acquisition, and do not claim it can find every textbook.

## Khan Academy transcripts

The official video-player help page says a video has closed captions (the CC control) and an "Interactive transcript": "Under any video, select Transcript." `[V]` https://support.khanacademy.org/hc/en-us/articles/204794840-What-features-does-the-video-player-have (updated 2021-09-20, fetched 2026-12-06).

English captions are described as professionally created, typically 2-4 weeks after a video is added. `[V]` https://support.khanacademy.org/hc/en-us/articles/226430308-How-are-the-English-captions-created (updated 2023-06-23; the body was not re-fetched in full this pass beyond the help-center listing, so treat the timing detail as `[S]` if you need the exact interval).

A public API for those transcripts was not found. A Khan Academy staff reply on a 2022 help-center post says Khan Academy "no longer has a public API." `[S]` https://support.khanacademy.org/hc/en-us/community/posts/10760720860813-API-Key

Terms, fetched 2026-12-06:

- You may link to materials on khanacademy.org. Using or embedding videos, articles, or exercises in a distinct offering is under a CC BY-NC-SA license, with required attribution (including a link to www.khanacademy.org and the notice that all Khan Academy content is available for free there) and a non-commercial clause. `[V]` https://support.khanacademy.org/hc/en-us/articles/202262954-Can-I-use-Khan-Academy-s-videos-name-materials-links-in-my-project (updated 2026-07-15).
- The Terms of Service guidance says you may only use the services for personal, non-commercial use, and you must not "Use scraping tools, bots, or other tech to copy or extract data from our site" or "Use Khan Academy content or data to train, test, or develop AI models or machine learning tools." `[V]` https://support.khanacademy.org/hc/en-us/articles/42929097425037-What-s-allowed-and-not-allowed-under-Khan-Academy-s-Terms-of-Service (updated 2026-01-27).

Implication (judgment, not legal advice): homeworky must not scrape Khan Academy or call an unofficial API. The user may paste or attach a transcript they took from the official player, and homeworky should keep the lesson link and the required attribution. Prefer local routes if that text is sent to a model. Whether even a user-pasted transcript may go to a third-party API is an [open question](../open-questions.md).

## YouTube captions

YouTube Data API v3 `captions.download` "requires permission to edit the video's captions." `[V]` https://developers.google.com/youtube/v3/docs/captions/download (updated 2026-12-03). `captions.list` can list track metadata. A Google Issue Tracker reply dated 2026-12-01 states there is no supported way to download caption tracks from public videos the authenticated user does not own or have permission to edit, and that this is intended behavior. `[V]` https://issuetracker.google.com/issues/591300918

The YouTube API Services Developer Policies (updated 2026-11-06) say you must not use undocumented APIs, and "must not, and must not encourage, enable, or require others to, directly or indirectly, scrape YouTube Applications or Google Applications, or obtain scraped YouTube data or content." `[V]` https://developers.google.com/youtube/terms/developer-policies

Implication (judgment, not legal advice): homeworky must not scrape YouTube, must not call unofficial transcript endpoints, and must not add a caption-downloading crate. The supported path is a transcript the user supplies (for example after using YouTube's own transcript UI), stored locally and used only with opt-in. Official `captions.download` is only in play if the user can authorize as an editor of that video.

## Recommendation

No new dependency in this change. Course readings the user already has, and optional Nemalo lookups against a library they control, are the first book path. Video lessons start as user-supplied transcripts or caption files, with the lesson link kept, always opt-in, never scraped.
