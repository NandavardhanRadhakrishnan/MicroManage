# MicroManage — Design

Date: 2026-12-20 · Status: scope agreed, not yet planned

## Intent

People who run the same Claude Code agents over and over for real tasks can't see inside a run. Until now the only option was asking Claude to read the logs and explain them afterwards, which gives an answer that can change from one asking to the next and can't be checked. MicroManage is a free, local, native desktop app. It reads Claude Code transcripts from finished runs and **calculates** where time and tokens went, and how orchestrators and subagents behaved toward each other. The user decides whether an agent improved. MicroManage only shows the data.

The name is the joke (the user gets to be the toxic manager of their agents). The app itself has no persona, no roasts, and no themed commentary.

**Audience:** devs who run repeated agent workflows (e.g. a `code-reviewer` subagent run dozens of times). Not vibecoders, not enterprise teams.

**Why transcripts:** people realise they need observability *after* a few runs, so the tool must work on history that already exists, with nothing to set up first.

## Goals (v1)

1. **Run breakdown.** A waterfall of orchestrator, subagents and tool calls on one timeline. Time is split into **model**, **tools** (per tool), **waiting** (on the user, the coordinator, or a permission prompt) and **other**. Tokens per agent and per turn (input, cache read, cache write, output, thinking).
2. **History per agent type.** All runs of one agent type (e.g. `code-reviewer`) side by side: duration, tokens, tool mix, trend over time.
3. **"Why was this one different?"** Select the slow or expensive runs on a duration or token heatmap. The app shows which attributes (model, definition version, tool counts, brief length, project) are over-represented in the selection compared to the rest. This copies HyperDX/ClickStack "Event Deltas" and is pure counting.
4. **Delegation inspector.** Brief → actions → handback side by side for any subagent, with automatic flags:
   - **Rediscovery:** the child repeats a read, search or fetch (same tool and same file, URL, pattern or query) that its parent already did before spawning it.
   - **Sibling overlap:** subagents spawned by the same parent make identical tool calls or touch the same files.
   - **Repeated or discarded work:** after a handback, the parent redoes calls the child made, or spawns the same agent type again for the same work.
   - "Instructions too broad" and "misunderstood the task" are **not** flagged. They are left to the user's judgment, and the inspector puts the evidence side by side, including any follow-up corrections from the parent.
5. **Before/after by version.** Each run is matched to the git version of its agent definition (`.claude/agents/<type>.md`) and of `CLAUDE.md`, using commit times against run timestamps. The two sides are compared as plain numbers.
6. **Search across everything**, in the style of Kibana Discover: a query bar, a histogram of events over time, a sidebar of fields with value counts, and rows that expand. Every number in the app links back to the transcript lines it came from.

## Non-goals (for now)

- Watching runs live. Only finished runs are shown.
- Codex, Cursor, or any agent besides Claude Code (Codex writes local session files, so it's a likely next step).
- SDK or OpenTelemetry instrumentation.
- Teams, accounts, hosting, sync, payment.
- Grading outcomes or scoring success.

## Anti-goals (these would sink it even if it works)

- **Any AI or model call, for any reason.** No agent inside it, no API key, no "summarise this run".
- Any number produced by anything except parsing, arithmetic and exact matching. Same input always gives the same output.
- MicroManage judging whether an agent improved.
- Turning into another token-cost counter (ccusage, tokscale and codeburn already fill that space).
- Transcript data leaving the machine. There are no network calls at all.
- Silently showing wrong numbers when Claude Code changes its transcript format.

## Where it sits in the market

| Space | Examples | Gap MicroManage fills |
|---|---|---|
| Local Claude Code dashboards | agents-observe, agent-trail, Token Dashboard, claude-usage, ObservAgent | They show what happened. None treat delegation as something to inspect, and none compare repeated runs. |
| Production LLM observability | Langfuse, LangSmith, Arize Phoenix, Braintrust, Weave | Built around an SDK, for teams shipping apps. They compare test runs over a dataset, not repeated real runs. |
| Cost CLIs | ccusage, tokscale, codeburn | Cost only. |
| Run-diff libraries | agent-run-diff, tracediff, agent-trajectory-diff | No UI, no product. |

Goals 3–5 set MicroManage apart. Goals 1, 2 and 6 are the basics people expect.

## Constraints

- Must build and run on Windows, macOS and Linux.
- A heavy user's transcript folder can reach hundreds of MB of JSONL across hundreds of files. The first index should take seconds, and every later open should feel instant.
- The transcript format is undocumented and changes between Claude Code versions (the facts below were observed on 2.1.x).

## Approaches considered

| Approach | Trade-off | Outcome |
|---|---|---|
| **Rust + GPUI + gpui-component** | Polished UI built for dense information (Zed is the proof), virtualized DataTable, charts including Sankey. But it's 0.x with API churn and thin docs, the waterfall and heatmap must be painted on canvas, and compiles are slow. | **Chosen** by the user: native, fast, no web tech. |
| Rust + egui | Quickest way to build data tools, with precedents in Rerun and puffin. Looks like a dev tool. | Fallback if GPUI churn becomes painful. |
| Go + Gio/Fyne | Very few data-view widgets. | Rejected. |
| TypeScript/Node + SQLite + web UI | One language, `npx` install. | Rejected: the user doesn't want web tech. |
| Python + DuckDB + web UI | Fast analytical queries, but two languages and web tech. | Rejected. |
| Export to OTel and view in local HyperDX/Phoenix | Fastest to see something, but generic spans can't show the delegation inspector or git versions, and it needs Docker. | Rejected as a product. Fine as a throwaway experiment. |

## Decided (the "how")

- **Rust workspace with two crates:**
  - `micromanage-core`: discovery, parsing, indexing, all metrics, detectors, git version matching. **No UI dependency.** Testable on its own against fixed transcript files.
  - `micromanage-app`: the GPUI front end (upstream Longbridge `gpui-component`, not a fork). It only reads what core produces.
  - Keeping them separate means the UI could switch to egui without touching any number.
- Parsing uses serde plus rayon in parallel. The index is SQLite (rusqlite, bundled), kept in the OS cache dir and rebuilt incrementally from file size and modification time.
- Distributed as a single binary (GitHub releases or `cargo install`).

## Transcript facts (verified against real transcripts, 2026-12-20)

- **Location:** `~/.claude/projects/<cwd-slug>/<sessionId>.jsonl`. Respect `CLAUDE_CONFIG_DIR` if set.
- **Subagents:** `<sessionId>/subagents/agent-<agentId>.jsonl` plus `agent-<agentId>.meta.json` (`agentType`, `description`, `toolUseId` linking to the parent's spawning tool_use, `spawnDepth`, `pickedEffortModel`, `finished`).
- **Parent spawn:** an assistant `tool_use` named `Agent` (older name `Task`) with input `{description, subagent_type, prompt}`. The child's first `user` line is the brief.
- **Handback:** the child calls the `SubagentHandback` tool. Later instructions from the coordinator arrive as `user` text beginning "The coordinator sent a message while you were working:".
- **Line types seen:** `user`, `assistant`, `attachment`, `api-request`. `api-request` holds `params` (model, max_tokens, thinking and so on) but **not** the system prompt or messages. The system prompt is therefore only recoverable from the agent definition file in git.
- **Every line** has an ISO `timestamp`, and lines carry `version` (the Claude Code version).
- **Token trap:** a single API response is split across several `assistant` lines, one per content block (`apiBlockIndex`), and **each line repeats the full `usage`**. Always dedupe by `message.id`. Counting per line roughly doubles the totals.
- **Model:** take it from each `assistant` message's `model`. It can differ from `pickedEffortModel` in the meta file.

## Time attribution (initial definitions; refine during the build)

- **Tool time:** the `tool_use` timestamp to the matching `tool_result` timestamp. A foreground `Agent`/`Task` call is the exception: its time is **waiting on subagent**, not tool time (decision D-4).
- **Model time:** the last inbound line (user or tool_result) to the next `assistant` line.
- **Waiting** has four kinds: **user**, **coordinator**, **permission prompt** and **subagent** (decision D-3). It is the gap after a `SubagentHandback` or the end of a turn, up to the next inbound message, labelled "coordinator" or "user" where the transcript makes that clear. An orchestrator that ends its turn while a background subagent works, and is woken by that subagent's completion notice, is waiting on subagent. Permission waits come from the `permissionDecision` field.
- **Other:** whatever is left, shown and never hidden.
- **Why waiting matters:** in a typical background subagent that hands back to its coordinator, most of the wall-clock time can be waiting rather than work (one sampled run was ~85% waiting). The breakdown must make this obvious.

## Builder's calls (settled while writing; open to change)

- **Run definition:** a top-level session counts as a run only if it spawned at least one subagent. Other sessions are hidden by default behind a toggle.
- **Finished (decided by the user):** MicroManage never guesses that a top-level session is over. New sessions wait in an "awaiting sign-off" list until the user marks them finished, and only then are they analysed as runs. A subagent counts as finished when its meta has `finished: true`.
- **Grouping:** subagent `agentType` is the unit of comparison. The top-level orchestrator is grouped per project.
- **Worktree projects** (`<project>--claude-worktrees-<branch>`) group under their parent project, with the branch kept as an attribute.
- **Uncommitted definitions:** runs whose definition can't be matched to a commit are labelled "unknown version", never guessed.
- **Tokens first.** Dollar estimates are a secondary column that comes from a user-editable price table shipped with the app, labelled as an estimate. Subscription users mostly care about tokens.
- **Unknown format:** if a version adds or removes fields the parser relies on, the run is marked "unparsed (version X)" with the reason. It is never partially counted.

## Left to the builder

- Screen layout and navigation in GPUI.
- The SQLite schema.
- How the waterfall and heatmap are painted.
- Fixture selection (anonymised or synthetic transcripts committed to the repo; never read `~/.claude` in tests).
- The exact Event Deltas attribute set and how it's ranked.
