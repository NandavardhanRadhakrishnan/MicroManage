# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Status

Pre-code. Scope is agreed in `docs/superpowers/specs/2026-12-20-micromanage-design.md`, which is the source of truth for goals, non-goals and the verified transcript format. The next step is an implementation plan, not code. No build or test commands exist yet; add them here once the Cargo workspace is scaffolded.

## What this is

A free, local, native desktop app (Rust + GPUI) that reads **finished** Claude Code transcripts and shows deterministic metrics for repeated agent runs: where time and tokens go, and how orchestrators delegate to subagents. The "toxic manager" theme is only the name. The app has no persona or commentary.

## Hard rules

- **No AI or model calls, anywhere.** No API keys, no summarisation, no LLM-generated text or numbers. Everything is parsing, arithmetic and exact matching, and the same input must give the same output.
- **No network access.** Transcript data never leaves the machine.
- **Show, don't judge.** Never score runs or declare an agent "improved". The user decides.
- **The user decides when a session is finished.** Never infer it from idle time. New sessions wait in an "awaiting sign-off" list until the user marks them done.
- **Fail loudly on unknown transcript formats.** Mark a run "unparsed (version X)" rather than counting it partially.
- Every number shown must be traceable back to the transcript lines it came from.

## Planned architecture

A Cargo workspace with two crates. Keep this boundary strict:

- `micromanage-core` handles discovery, JSONL parsing (serde + rayon), the SQLite index (rusqlite, bundled, in the OS cache dir), time and token attribution, delegation detectors (rediscovery, sibling overlap, repeated work), and matching agent definitions to their git version. **It must not depend on any UI crate.**
- `micromanage-app` is the GPUI front end using upstream Longbridge `gpui-component` (not a fork). It renders core output only and computes no metrics. The boundary exists so the UI could be swapped (egui is the fallback) without touching any number.

## Transcript gotchas (verified against real transcripts)

- Layout: `~/.claude/projects/<cwd-slug>/<sessionId>.jsonl`. Subagents are at `<sessionId>/subagents/agent-<id>.jsonl` plus `.meta.json` (`agentType`, `toolUseId` → the parent's `Agent`/`Task` tool_use, `finished`). Respect `CLAUDE_CONFIG_DIR`.
- **Each API response is split across several `assistant` lines (one per content block), and every line repeats the full `usage`. Dedupe by `message.id`, or token totals roughly double.**
- `api-request` lines carry request `params` but not the system prompt or messages. The system prompt is only recoverable from `.claude/agents/<type>.md` in the user's project git history.
- Take the model from each `assistant` message, not from `pickedEffortModel` in the meta file. They can differ.
- Tests use fixture transcripts copied into the repo. Never read the real `~/.claude` from tests.
