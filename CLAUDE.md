# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Status

The Cargo workspace is scaffolded. Scope is in `docs/superpowers/specs/2026-12-20-micromanage-design.md`, which is the source of truth for goals, non-goals and the verified transcript format. The build order for core is `docs/superpowers/plans/2026-12-20-micromanage-core.md`.

## Commands

```
cargo build --workspace                                   # first app build takes ~7 min (GPUI)
cargo test --workspace                                    # all tests
cargo test -p micromanage-core                            # core only, fast
cargo clippy --workspace --all-targets -- -D warnings     # CI fails on any warning
cargo fmt --all
bash scripts/check-deps.sh                                # core has no UI or network crates
cargo run -p micromanage-app                              # open the app
cargo run -p micromanage-app -- --smoke                   # open, draw two frames, quit
cargo run -p micromanage-app --example spike [-- --bench] # GPUI performance check; rerun after GPUI upgrades
```

CI (`.github/workflows/ci.yml`) runs fmt, clippy, tests and the dependency check on Windows, macOS and Linux.

UI text comes from `docs/design/strings.yml`, loaded by `rust_i18n::i18n!` in `micromanage-app`. Never hard-code UI text.

## What this is

A free, local, native desktop app (Rust + GPUI) that reads Claude Code transcripts and shows deterministic metrics for repeated agent runs: where time and tokens go, and how orchestrators delegate to subagents. The "toxic manager" theme is only the name. The app has no persona or commentary.

## Hard rules

- **No AI or model calls, anywhere.** No API keys, no summarisation, no LLM-generated text or numbers. Everything is parsing, arithmetic and exact matching, and the same input must give the same output.
- **No network access.** Transcript data never leaves the machine.
- **Rank recoverable waste only.** Show measures with context. Never rank agents or runs by consumption.
- **Every chat is visible.** Analyse all parsed sessions, including solo chats and unfinished agents. Never infer liveness from idle time or file modification time.
- **Fail loudly on unknown transcript formats.** Mark a run "unparsed (version X)" rather than counting it partially.
- Every number shown must be traceable back to the transcript lines it came from.

## Planned architecture

A Cargo workspace with two crates. Keep this boundary strict:

- `micromanage-core` handles discovery, JSONL parsing (serde + rayon), the SQLite index (rusqlite, bundled, in the OS cache dir), time and token attribution, delegation detectors (rediscovery, sibling overlap, repeated work), and matching agent definitions to their git version. **It must not depend on any UI crate.**
- `micromanage-app` is the GPUI front end using upstream Longbridge `gpui-component` (not a fork). It renders core output only and computes no metrics. The boundary exists so the UI could be swapped (egui is the fallback) without touching any number.

## Transcript gotchas (verified against real transcripts)

- Layout: `~/.claude/projects/<cwd-slug>/<sessionId>.jsonl`. Subagents are at `<sessionId>/subagents/agent-<id>.jsonl` plus `.meta.json` (`agentType`, `toolUseId` → the parent's `Agent`/`Task` tool_use, `finished`). Respect `CLAUDE_CONFIG_DIR`.
- **Each API response is split across several `assistant` lines (one per content block), and every line repeats the full `usage`. Dedupe by `message.id`, or token totals roughly double.**
- Newer versions (seen in 2.1.317 and later) record the system prompt and messages through `api-request`, `api-request-shape` and `api-request-blob`. Core rebuilds them in `context.rs`. Older versions do not record them. See the [Lifetime format](docs/superpowers/specs/2026-12-23-lifetime-design.md).
- A `SubagentHandback` can reach the parent as a `user` line with `isMeta: true` and `origin.kind: "peer"`. Its text is wrapped; `origin.handbackReportText` holds the report alone. An `Agent` result with `isAsync: true` only says the agent started, even when the call set no `run_in_background`.
- Take the model from each `assistant` message, not from `pickedEffortModel` in the meta file. They can differ.
- Tests use fixture transcripts copied into the repo. Never read the real `~/.claude` from tests.

<!-- hopback:begin -->
## Hopback

This project uses Hopback for project continuity. Read `.hopback/HOPBACK.md` at the start of a session and follow it: record project-level changes with the `hopback` command, and when the developer asks to park, follow its parking procedure.
<!-- hopback:end -->
