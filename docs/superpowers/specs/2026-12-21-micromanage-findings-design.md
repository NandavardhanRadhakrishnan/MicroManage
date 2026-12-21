# MicroManage — Findings, baselines and user-defined groups

Date: 2026-12-21 · Status: design agreed, not yet planned · Supersedes parts of `2026-12-20-micromanage-design.md`

Decisions behind this document: D-15 (the "no judging" anti-goal withdrawn), D-16 (user-defined groups), D-17 (sign-off removed), D-18 (labels, not a done flag). Feedback F-14.

## Intent

MicroManage computes a great deal and concludes nothing. Every screen is organised around *one run* (the breakdown, the timeline, the line detail pane) or *one agent's distribution* (the heatmap, the trend, Event Deltas). All of them answer "what did this look like." None answer "what should I change." In the developer's words, what exists so far is "a glorified json viewer."

The gap is not presentation. Three things make that concrete:

- `detect.rs` computes rediscovery, sibling overlap and repeated work by exact tool-and-target match. Shipped in T-9. **Its only caller in the workspace is a benchmark example.** No screen uses it, and a `Flag` carries no cost.
- `ToolResult.is_error` is parsed and shown for a single call in the detail pane. **Nothing counts errors.**
- `cache_write`, `cache_write_1h` and `cache_read` are parsed *and priced*, and shown per line. **Nothing adds them up into "this run paid 1.25x for bytes it already had."**

This design adds a findings layer: deterministic detections of work that demonstrably produced nothing, each with a cost and each traceable to the transcript lines behind it. It also replaces automatic grouping with user-defined groups, removes the sign-off gate, and puts cross-run baselines on ratios instead of absolutes.

## Why these detections and not others

The detections below were chosen by reading what engineers actually debug in agentic systems, then keeping only the suspects computable from Claude Code transcripts by parsing, arithmetic and exact matching.

**The empirical base.** The MAST taxonomy (Cemri et al., arXiv 2503.13657; 14 failure modes over 1,642 annotated traces from 7 frameworks) finds the single most common failure mode across the whole dataset is **FM-1.3 Step repetition — "unnecessary reiteration of previously completed steps in a process", 15.7%**. That is precisely what `detect.rs` already computes and never shows. Most other MAST modes (reasoning-action mismatch 13.2%, disobey task specification 11.8%, incorrect verification 9.1%) require semantic judgment and are therefore out of scope permanently, not merely unbuilt.

**Anthropic's multi-agent post** reports the same failure from production: briefs vague enough that "one subagent explored the 2021 automotive chip crisis while 2 others duplicated work investigating current 2025 supply chains"; spawning "50 subagents for simple queries"; and sequential subagent execution that was "painfully slow", where spawning 3-5 subagents in parallel "cut research time by up to 90%". Its token economics: agents use about 4x the tokens of chat and multi-agent systems about 15x, and "token usage by itself explains 80% of the variance" in performance.

**Anthropic's context-engineering post** gives the mechanism — context rot, "as the number of tokens in the context window increases, the model's ability to accurately recall information from that context decreases", which it calls "a performance gradient rather than a hard cliff". It gives **no numeric threshold**; the 30k and 100k figures circulating in secondary blogs are unverified and must not be built in. Its stated healthy delegation ratio: a subagent "might explore extensively, using tens of thousands of tokens or more, but returns only a condensed, distilled summary of its work (often 1,000-2,000 tokens)".

Anthropic's list of what to measure is four things: **"the total runtime of individual tool calls and tasks, the total number of tool calls, the total token consumption, and tool errors."** MicroManage displays three; tool errors are parsed and uncounted.

**Cache behaviour is the largest measured cost, and it is Claude-Code-specific.** The Claude Code team states they "run alerts on our prompt cache hit rate and declare SEVs if they're too low". Independently, a developer measured subagent cache behaviour **from the same JSONL files MicroManage parses** (~95 sessions, ~1,800 subagents, anthropics/claude-code issue #74318): a subagent cold start is about 37k tokens of which only ~950 (~3%) is the unique task; a subagent whose same-type sibling ran within five minutes hits the shared prefix 85% of the time, falling to 45% with no recent sibling; a parent blocked on a child suffers a "96% true cache death" at a median idle gap of about nine minutes. They used `input_tokens`, `cache_creation_input_tokens`, `cache_read_input_tokens` and the `ephemeral_5m`/`ephemeral_1h` split, and hit the same dedupe-by-`message.id` trap this project already handles. Their headline: roughly 14% of subagent prompt spend and 8% of total spend was recoverable. **This is existence proof that the numbers this design calls for are derivable from the files MicroManage already reads.**

**A genuine disagreement between the playbooks, which the app must not resolve.** Anthropic parallelises subagents and reports a 90% time cut. Cognition's "Don't Build Multi-Agents" rules that out by default, on the principle that "Actions carry implicit decisions, and conflicting decisions carry bad results", because siblings "cannot not see what the other was doing". MicroManage shows that siblings ran sequentially and what the serialisation cost in wall time. It does not recommend parallelising them — which is why serialised siblings is a *measure*, not a ranked finding (see below).

## Goals

1. **A findings layer in core**, separating two kinds of output: **findings** (recoverable waste, with a cost, ranked) and **measures** (facts that exist in every run, shown with a baseline, never ranked).
2. **Per-run output on the run breakdown.** Findings ranked by cost, each opening its lines through the existing number affordance; measures shown as facts.
3. **A cross-run roll-up** grouping findings by kind and by group and ranking them by total cost — "`Read src/parse/mod.rs` rediscovered in 9 of 12 runs, about 160k tokens."
4. **Baselines built on ratios, not absolutes**, so runs of different sizes are comparable.
5. **User-defined groups**, auto-seeded by agent name, that the user may merge, split and rename.
6. **No sign-off gate.** Every chat in the folder is visible the moment the app opens.
7. **Optional labelling from inside Claude Code**, which pre-fills a group and never becomes a prerequisite.

Every finding and measure except the cache model is computed from a single `Session`, so the first run shows real output. The cache model needs sibling and parent context across sessions; see Decided.

## Non-goals

- Live runs, other agent harnesses, SDK or OpenTelemetry instrumentation, teams, sync, payment — unchanged from the original spec.
- Semantic failure modes. Anything requiring interpretation of whether an agent understood, verified or completed a task. Most of MAST is permanently out of scope.
- A similarity score between runs. Exact-duplicate briefs are a cohort; "similar enough" is not.
- Suggesting fixes. The app names and prices the waste; what to change is the user's call.
- **Splitting a session into several runs.** A label names a whole session. One session genuinely does often contain several unrelated tasks, and this design does **not** solve that — marking a boundary inside a session would change run identity across core, the index and the app. Stated so it is not mistaken for solved.

## Anti-goals

- **Any AI or model call, any network access, any non-deterministic number.** Unchanged, and absolute.
- **Ranking runs or agents by consumption.** Per D-15 the old anti-goal against judging is withdrawn, but it is replaced by a narrower one, and the distinction is load-bearing. Anthropic found token usage explains 80% of performance variance: an app that ranked runs as "better" for being cheaper would be advising people to make their agents worse. MicroManage ranks **waste** — work that demonstrably produced nothing — and never ranks consumption. "This call was repeated 9 times, 160k tokens" is a finding. "This run used fewer tokens" is not.
- **Prescribing architecture.** Where the playbooks disagree (parallel vs sequential subagents), the app reports the fact and its cost and recommends nothing. This is why serialised siblings is a measure rather than a ranked finding.
- **Inventing thresholds.** No number enters the code because a blog post reported it. Two things are *not* inventions and are allowed: Anthropic's published cache TTLs (five minutes and one hour) and Claude Code's documented 25,000-token tool-result cap. Both are facts about the system being measured. Anything fitted from someone's sample — the ~37k cold start, the 85%/45% hit rates, the ~9-minute idle gap — is cited as context in this document and never built in.
- **Mutating transcripts.** MicroManage never writes to Claude Code's JSONL files. Reading them is the whole guarantee.
- **Requiring setup.** The original spec's premise — people need observability *after* a few runs, so the tool must work on existing history "with nothing to set up first" — still governs. Any hook or slash command is an enhancement for future sessions only.

## Constraints

- `micromanage-core` gains the findings module and must still depend on no UI crate (`scripts/check-deps.sh`).
- Every finding's and measure's numbers carry their `Vec<Source>`, like every other number in the app.
- All UI text goes in `docs/design/strings.yml`. Nothing hard-coded.
- The SQLite index lives in the OS **cache** dir. `schema.rs` keeps `signoff` across schema bumps and drops everything derived; user-owned data must follow that pattern, but a cache wipe still loses it. Hand-built groups are more valuable than sign-offs were.
- Three detections need a parser change and a `SCHEMA_VERSION` bump (see Decided), which forces a full re-index. The first index must still take seconds and later opens must still feel instant.

## Approaches considered

| Approach | Trade-off | Outcome |
|---|---|---|
| **A. Findings layer in core, surfaced per run** | Reuses `detect.rs`, the price table, `Source` traceability and the detail pane. Works at n=1, so the first run shows something. But findings live inside one run; nothing says what to fix across the whole setup. | **Chosen first.** Gets the core type right where determinism and traceability bite. |
| **B. Cross-run aggregate roll-up** | Directly answers "what do I change", and is the "differences across runs" framing the developer asked for. But it needs A's per-run layer underneath regardless, is thin until several runs exist, and adds a surface to a shell with two placeholder tabs. | **Chosen second.** Mostly aggregation over a type A already defines. |
| **C. Baseline annotations on existing numbers** | Cheapest, and the purest reading of "differences from the trend". But it says a run was slow without saying why, leaves `detect.rs` unused, and is still a JSON viewer — just a comparative one. | **Rejected as a feature; folded into A** as the `baseline` field. |

Approach C was the developer's own framing restated ("differences from the trend across runs"), and the reason it is not built standalone is the baseline problem they then raised themselves: on an initial run there is no trend. The resolution is that **absolute waste needs n=1 and deviation needs history** — and nearly every detection here is a within-run measurement, so the first run is not empty.

## Decided

### Findings and measures are different things

A *finding* names a **recoverable quantity**: work that produced nothing and that a change would remove. It carries a cost and is ranked.

A *measure* is a fact present in every run. It carries a number and a baseline, and is **never ranked and never thresholded**. This split is what stops the findings list from becoming nine rows on every chat — which would be a second JSON viewer, the exact defect this design exists to fix — without inventing hidden thresholds to suppress rows.

**Findings** (ranked by cost):

| Finding | Computed from | Parser work? |
|---|---|---|
| Repeated call (rediscovery, sibling overlap, repeated work) | `detect::detect()`, unchanged | None |
| Cache re-write | The cache model below | None |
| Permission wait | `WaitKind::Permission` summed per tool | None |
| Tool error | `ToolResult.is_error` counted per tool, with the duration and tokens of the failed call | None |

Permission wait is included as a finding although it is the user's own latency, because the fix is real, cheap and entirely in the user's hands: one line in their own settings. The cost is time, not tokens.

**Measures** (shown with a baseline, not ranked):

| Measure | Computed from | Parser work? |
|---|---|---|
| Serialised siblings | Children of one parent whose intervals do not overlap, with `AgentLaunch.is_async` false. Reported as the span minus the longest child. | None |
| Context growth | `cache_read` per response **is** the context size at that call; turn-over-turn deltas attribute growth to the turn that caused it | None |
| Delegation efficiency | The child's total tokens against its handback size, in characters | **Yes** |
| Oversized tool result | Result size in characters against the documented 25,000-token cap | **Yes** |
| Compaction | `summary` lines | **Yes** |

### Token counts are never estimated

Three measures need the size of text the transcript carries no `usage` number for. `ToolResult` in `transcript.rs` holds no content or size, and `index/events.rs` stores `text: None` for tool results — only `line_detail.rs` re-reads a single line on demand.

**These sizes are reported in characters, not tokens.** Characters are exact and traceable; a chars-per-token estimate would be the first non-exact number in the app, and a real tokenizer means shipping a vocab file to compute something the user never asked for. Where a character count is compared against a documented token cap, the comparison is stated as what it is: approximate, in the direction of the cap only.

This also corrects an error in the first draft of this document, which claimed the findings layer needed "essentially no new parsing." It does: tool-result size, handback size and compaction lines all require storing something new, a `SCHEMA_VERSION` bump, and therefore a full re-index.

### The cache model

The JSONL records how many tokens were written and read, never *which*. "Waste" therefore needs a model, and the decision is to use the cross-session one (the approach of issue #74318) rather than a within-run prefix model.

The model simulates cache expiry against **Anthropic's published TTLs** — five minutes for `ephemeral_5m`, one hour for `ephemeral_1h` — using the real timestamps in the transcripts. A write is counted as a re-write when an earlier write of comparable size by the same agent type would still have been live at that moment under its own TTL. Because the TTLs are documented facts about the system being measured rather than figures fitted from a sample, this is arithmetic over published constants, not an invented threshold.

Consequences that must be honoured:

- **It is a model, not an observation.** The transcript never says which bytes were cached. The number is therefore labelled exactly as dollar estimates are — a derived figure, clearly marked, never presented as a measurement. Determinism is unaffected: the same input gives the same output.
- **It needs more than one `Session`.** This is the one place goal 1's "computed from one Session" does not hold. The function takes the sibling and parent context it needs; everything else in the findings layer stays per-session.
- **Traceability still holds.** A cache re-write finding points at the write lines and at the earlier lines whose prefix it duplicates, so the user can check the arithmetic.
- The empirical figures from #74318 (~37k cold start, 85%/45% hit rates, ~9-minute idle gap) are **not** built in. They are this document's justification for building the model, not inputs to it.

### Baselines are ratios

`Metric` today is `WallMs`, `TotalTokens`, `OutputTokens`, `ToolCalls` — all four scale with task size, so comparing them across runs compares task size. That is the real defect behind "different runs are different chats". Baselines use scale-free ratios instead, mapped to the kinds they back:

| Ratio | Backs |
|---|---|
| `cache_read / (cache_read + cache_write + input)` | Cache re-write |
| Permission wait as a share of wall time | Permission wait |
| Repeated calls / total calls | Repeated call |
| Tool errors / tool calls | Tool error |
| Tokens per tool call | Context growth |
| Handback characters / child's total tokens | Delegation efficiency |
| Peak context against the 200k window | Context growth |

Serialised siblings, compaction and oversized results get **no baseline**; they are reported as facts for the run. A `Baseline` holds the group's median, p90 and n for the relevant ratio, and the distribution **excludes the run being compared**, so a run is never part of its own baseline.

A thirty-second run and a thirty-minute run have incomparable wall times and perfectly comparable cache hit rates. This also rescues the orchestrator grouping: sessions in one project share a CLAUDE.md, a tool set and a codebase, so their cache behaviour and permission friction are comparable even when their task sizes are not.

Absolutes stay where they are — per-run facts, not trend material.

### Groups replace automatic correlation, in two stages

Correlation today is exactly one thing: `AgentKey` (`agent_type` for subagents, `project` for orchestrators). `description`, `prompt`, `brief` and `tool_counts` are all parsed and none participate in grouping. A `code-reviewer` on a three-line diff and one on a two-thousand-line refactor share a median.

The fix is that the user decides what is comparable:

- The app shows **every chat in the folder** with its agent name.
- Groups are **auto-seeded by agent name**, so the app is useful with no setup and the default is right most of the time.
- The user may **merge, split and rename** groups. Their corrections are the durable data.
- Exact-duplicate briefs stay available as the one tight cohort — `detect.rs` already matches identical `description`/`prompt` for `spawn:<type>` repeats, so two runs of the same brief are genuinely the same task twice, and that needs no threshold.

**Sequencing (the developer's call).** Groups ship with the findings roll-up first. The Agents screen (T-17), `history::rows`, `keys`, `weekly_trend`, `compare_versions` and `deltas.rs` keep `AgentKey` for now, and a follow-up task migrates them onto groups, with `AgentKey` demoted to the seeding rule. Two grouping concepts coexist in the interim; the migration task exists so that is temporary rather than permanent.

A group is a set of **agent-runs**, not sessions — one row per subagent, matching what `history::rows` already produces — because three of the baseline ratios only mean anything for one of orchestrator or subagent. Whether a run may belong to several groups, and whether "split" means hand-picking or splitting on an attribute, is left to the builder.

### Sign-off is removed

This changes a hard rule in `CLAUDE.md` ("The user decides when a session is finished… New sessions wait in an 'awaiting sign-off' list"). The developer's call, after being told it was a stated rule: the rule is "not really that hard of a rule", and "I don't see any use for finished."

What replaces it:

- Everything in the folder is visible immediately. Nothing is gated.
- Per-run findings show for any chat, including chats with no subagents — cache waste, permission friction and context growth are meaningful without any delegation at all. This supersedes the original builder's call that a session counts as a run only if it spawned a subagent, and removes both filters in `history::rows` (`status != Finished || !is_run()`, and `!a.finished`).
- **Everything joins its group's baseline distribution by default**, and the user may **exclude** a run or a whole group from baselines when something looks wrong. The junk-chat worry is weaker than it appears precisely because baselines are ratios: a thirty-second chat's cache hit rate really is comparable to a long run's. The exclusion is a control used rarely, not a gate crossed always.
- **Liveness is reported only from observation.** A `SessionEnd` hook's `reason`, or a file observed growing while the app is open, is observation. A recent `mtime` alone is **not** — it is an idle-time inference, exactly what the old rule forbade, and the first draft of this document got that wrong. Absent real evidence, the app says nothing about whether a chat is live.

`CLAUDE.md` and the original spec must be edited when this is implemented, not before, so the repo never describes behaviour that does not exist.

### Labelling from inside Claude Code (optional)

A tag meaning "finished" buys nothing now. A tag carrying a **label** buys a lot, because grouping is the central concept and the user knows what the work was at the moment they finish it.

- The mechanism is a slash command whose single `Bash` call leaves an exact `tool_use` in the transcript, matched by the existing `call_key` machinery; or a hook writing a sidecar beside the index. **MicroManage only ever reads.**
- Both `Stop` and `SessionEnd` hooks receive `session_id` and `transcript_path` on stdin; `SessionEnd` also carries a `reason` (`clear`, `resume`, `logout`, `prompt_input_exit`, …), which distinguishes a deliberate quit from a resume. Official reference: `code.claude.com/docs/en/hooks`. A community claim of a 1.5s default timeout needs verifying before anything depends on it.
- A label **names a whole session** and pre-fills its group. It never marks a boundary inside a session (see Non-goals) and never creates a step. The app is fully usable by someone who never installs a hook, and every transcript predating installation has no label — which is exactly why this cannot be the ingest path.

### Relationship to the existing backlog

- **T-18 (delegation inspector) becomes the drill-down.** The roll-up is where a flag is found; T-18's brief / actions / handback view is where it is inspected. T-18 is reshaped to be opened from a finding rather than browsed, and keeps screen 04 and its existing strings. The flags stay `detect.rs`'s, so there is one source and two surfaces with distinct jobs.
- **T-19 (before/after by version)** is affected by the group migration, since `compare_versions` is keyed by `AgentKey` today.
- **T-20 (Search)** is, by its own description, another way to look at the same JSON, and overlaps the roll-up. Flagged for the developer to review rather than changed here.

## Left to the builder

- **How to cost a repeated call.** The duration of the duplicate is the obvious part; whether to also charge the tokens of the response that issued it, or the context the result added, is a real choice with no obviously right answer. Pick one, document it, make it the same everywhere.
- The ranking function for findings within a run and across runs: cost alone, or cost weighted by how often the finding recurs.
- Whether the roll-up is a new tab or a section of an existing screen, and what becomes of the two placeholder tabs.
- Where groups are stored: a `groups` table excluded from `DROP_DERIVED` like `signoff`, or beside `settings.toml`, which survives a cache wipe. The latter is likely, but the shape of the migration from existing sign-off state is the builder's.
- Whether a run may belong to several groups, and whether "split" hand-picks members or splits on an attribute.
- What the landing screen is once `Tab::Signoff` is gone, and whether `SessionStatus::AwaitingSignOff`, `Session.finished` and the `signoff` table are removed or retained unused.
- Whether context growth is shown as a curve, a per-turn table, or both.
- The minimum n before a baseline is shown at all, and how that is communicated.
- The exact grammar MicroManage matches for a label, and whether this repo ships the slash command and hook snippet for users to install.
- Screen layout, which separators resize, and which findings and measures earn a place on the run breakdown versus only the roll-up.
- Fixtures for each detection. Synthetic, committed, never the real `~/.claude`.
