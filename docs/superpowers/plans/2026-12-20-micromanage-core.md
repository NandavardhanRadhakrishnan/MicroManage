# MicroManage workspace and core Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Scaffold the Cargo workspace and CI, then build `micromanage-core`: discovery, parsing, run assembly, the SQLite index, time and token attribution, delegation detectors, git version matching, history aggregates, Event Deltas, search and price estimates. Each task is one backlog item (T-2 to T-14, with the T-22 GPUI test after T-2).

**Architecture:** Two crates. `micromanage-core` is a plain library with no UI and no network dependency. It turns transcript files into typed facts, where every fact keeps the file and line it came from. Then pure functions compute metrics from those facts. `micromanage-app` is a GPUI shell that only renders core output. The UI screens are out of scope here (T-15 onwards).

**Tech Stack:** Rust 2024 edition (stable 1.100), serde + serde_json, rayon, chrono, rusqlite (bundled), thiserror, gpui 0.3 + gpui-component 1.0 + rust-i18n 4 in the app only. Git through the `git` command line (local, no network).

**Spec:** `docs/superpowers/specs/2026-12-20-micromanage-design.md`. The design handoff is in `docs/design/`, and decisions D-2 to D-9 are in `.hopback/decisions.json`.

## Global Constraints

- No AI or model calls, no API keys, no network access anywhere. The same input always gives the same output.
- `micromanage-core` must not depend on any UI crate, and nothing in the workspace may pull in an HTTP or TLS client on purpose. `scripts/check-deps.sh` enforces this for core.
- Show, don't judge: no scores, no "improved" verdicts, no ranking of agents by goodness.
- Never decide that a session is finished. Top-level sessions wait for sign-off. A subagent is finished when its meta has `finished: true`.
- Unknown or changed format: the run is "unparsed (version X)" with a reason. It is never partially counted.
- Every number carries the transcript lines it came from (`Traced<T>`).
- Tests use the fixtures in `crates/micromanage-core/tests/fixtures/`. Never read the real `~/.claude`. Tests that need `CLAUDE_CONFIG_DIR` pass the directory explicitly instead of setting the process environment.
- Tokens are deduped by `message.id`. Usage comes from the **last** line of a message in file order (in real transcripts, the 15 messages out of ~11,800 whose repeated usage differs all grow, so the last line is final). All other lines of that message are "same message" sources.
- Thinking tokens are a part of output, never added to it. A missing `output_tokens_details.thinking_tokens` is `None`, not 0 (D-5).
- The model comes from each assistant message's `model`, never from `pickedEffortModel`.
- UI text lives only in `docs/design/strings.yml` (rust-i18n v2 format). `docs/design/export/` is reference only and is never shipped or ported.
- No personal data in committed files. Fixtures are synthetic.

## Review Focus

1. **The same message in two files.** About 290 message ids in real transcripts appear in more than one file (resumed sessions and subagent copies). A person expects tokens to be counted once. Test: `index::tests::message_copied_across_sessions_counts_once` (Task 7).
2. **Parallel tool calls.** One response with three `tool_use` blocks gives interleaved lines and overlapping tool intervals. Expected: the time split still sums exactly to wall time, with no negative or double-counted time. Test: `attribution::tests::parallel_tools_sum_to_wall_time` (Task 8).
3. **A truncated last line.** A file that ends with half a JSON line (crash, or copied while being written). Expected: the run is unparsed with "line N is not valid JSON", not silently shortened. Test: `parse::tests::truncated_last_line_is_unparsed` (Task 5).
4. **A subagent file with no matching parent tool_use** (parent file edited, or the spawn lost). Expected: the subagent is still listed, as "parent call not found", and is not dropped. Test: `run::tests::orphan_subagent_is_kept` (Task 6).
5. **Windows paths in tool targets.** `C:\x\a.rs` and `C:/x/a.rs` are the same file. Expected: detectors match them, and nothing else is normalised. Test: `detect::tests::path_separators_match` (Task 9).

---

## File structure

```
Cargo.toml                         workspace, shared deps and lints
rust-toolchain.toml                stable
.github/workflows/ci.yml           fmt, clippy, test, dep check on 3 OSes
scripts/check-deps.sh              core has no UI or network crates
crates/micromanage-core/
  src/lib.rs                       module list and re-exports
  src/source.rs                    LineRef, Source, Traced<T>
  src/time.rs                      Ts (ms since epoch), parse_ts
  src/discovery.rs                 T-4
  src/transcript.rs                parsed facts (output of the parser)
  src/parse/{mod,raw,gate}.rs      T-5
  src/run.rs                       T-6
  src/index/{mod,schema}.rs        T-7
  src/attribution.rs               T-8
  src/detect.rs                    T-9
  src/version.rs                   T-10
  src/history.rs                   T-11
  src/deltas.rs                    T-12
  src/search/{mod,query}.rs        T-13
  src/prices.rs, prices.toml       T-14
  tests/fixtures/claude/...        T-3 (a fake CLAUDE_CONFIG_DIR)
  tests/fixtures/README.md         what each fixture covers
scripts/gen_fixtures.py            generates the fixture JSONL deterministically
crates/micromanage-app/
  src/main.rs                      GPUI window, i18n from docs/design
  examples/spike.rs                T-22 only; deleted after the decision
```

Unit tests sit next to the code (`#[cfg(test)] mod tests`). Fixture-driven tests sit in `crates/micromanage-core/tests/`.

---

### Task 1 (T-2): Workspace, app shell, CI

**Files:** create everything under "File structure" that is not tied to a later task. Modify `CLAUDE.md` (build and test commands, status).

**Interfaces:**
- Produces: crate `micromanage_core` (lib), binary `micromanage` from `micromanage-app`. The workspace sets `[workspace.lints.rust] unsafe_code = "forbid"` and clippy `all = warn`. CI runs clippy with `-D warnings`.

- [ ] **Step 1:** Write the workspace `Cargo.toml` (`resolver = "3"`, members `crates/*`, edition 2024, `[workspace.dependencies]` pinning serde 1, serde_json 1, rayon 1.12, chrono 0.4 (no default features apart from `std`, `serde`), rusqlite 0.44 with `bundled`, thiserror 2, tempfile 3 (dev), gpui 0.3, gpui-component 1.0, rust-i18n 4).
- [ ] **Step 2:** `micromanage-core` with `lib.rs` exporting `pub fn version() -> &'static str` and a test `version_is_crate_version` that asserts it equals `env!("CARGO_PKG_VERSION")`.
- [ ] **Step 3:** `micromanage-app/src/main.rs`: `rust_i18n::i18n!("../../docs/design", fallback = "en")`. It opens one window titled `t!("app.name")` that shows the text `t!("empty.title")`. No metrics.
- [ ] **Step 4:** `scripts/check-deps.sh`: run `cargo tree -p micromanage-core -e normal --prefix none` and fail if any line matches `^(gpui|gpui-component|egui|eframe|winit|reqwest|hyper|ureq|curl|isahc|h2|rustls|native-tls|openssl|tokio) `. Print the offending crate.
- [ ] **Step 5:** CI workflow: matrix `windows-latest`, `macos-latest`, `ubuntu-latest`. Linux installs GPUI's system packages (`libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libx11-xcb-dev libxcb1-dev libfontconfig-dev libasound2-dev`). Steps: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `bash scripts/check-deps.sh`. Cache with `Swatinem/rust-cache@v2`.
- [ ] **Step 6:** Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `bash scripts/check-deps.sh` locally. Expected: all pass. Then `cargo run -p micromanage-app` opens the window.
- [ ] **Step 7:** Update `CLAUDE.md` (status, commands) and commit.

### Task 2 (T-22): GPUI test on Windows

A throwaway test of the riskiest parts of the UI before real UI work starts. The outcome is evidence for an **open** decision, "Stay on GPUI or switch to egui?", which the developer makes.

**Files:** `crates/micromanage-app/examples/spike.rs`, plus notes in the decision.

- [ ] **Step 1:** Canvas waterfall: 3,000 bars from a seeded generator (no randomness at run time), painted with `canvas` and `paint_quad`, with the waiting bars hatched (`pattern_slash` if it exists). Ctrl+scroll zooms around the pointer, Shift+scroll pans, and hovering shows the bar's index.
- [ ] **Step 2:** A gpui-component `DataTable` (or whatever 1.0 calls it) with 10,000 virtualised rows and 6 columns.
- [ ] **Step 3:** Measure: clean build time, incremental build time after touching `spike.rs`, binary size, and whether hover and scroll stay smooth. Note any API that differs from `docs/design/widgets.md` and any network crate gpui pulls in (`cargo tree -p micromanage-app -i <crate>`).
- [ ] **Step 4:** Record the decision as open, with the evidence in `context` and the options "Stay on GPUI" and "Switch to egui". If a widget named in `widgets.md` is missing, flag T-1 for review with `hopback architecture change`.

### Task 3 (T-3): Fixture transcript set

**Files:** `scripts/gen_fixtures.py`, `crates/micromanage-core/tests/fixtures/claude/projects/**`, `crates/micromanage-core/tests/fixtures/README.md`, `crates/micromanage-core/tests/fixtures_smoke.rs`.

The generator is plain Python 3 with fixed timestamps and ids, so running it twice gives byte-identical files. Its output is committed. Lines copy the real shape (`parentUuid`, `isSidechain`, `uuid`, `timestamp`, `sessionId`, `version`, `cwd`, `gitBranch`, `message{id, model, role, content, stop_reason, usage}`, `apiBlockIndex`, `toolUseResult`, `permissionDecision`, `origin`), with invented paths under `/work/alpha`.

| Project slug | Session | Covers |
|---|---|---|
| `-work-alpha` | `s-orchestrator` | Read and Grep before spawning; foreground `Agent` (`code-reviewer`) and older `Task` (`test-writer`); responses split across lines with repeated usage, one whose usage grows; parallel tool calls; thinking tokens present and missing; a Bash call with a user permission decision; child repeats the parent's Read (rediscovery); both children Read the same file (sibling overlap); parent re-Reads a child's file after the handback (repeated work) |
| `-work-alpha` | `s-background` | `run_in_background` spawn (`isAsync: true`), parent ends its turn, `<task-notification>` wakes it; child calls `SubagentHandback`, then gets a coordinator message |
| `-work-alpha` | `s-solo` | No subagents |
| `-work-alpha` | `s-respawn` | Spawns `code-reviewer` twice with the same description (repeated work) |
| `-work-alpha` | `s-nested` | Child spawns a grandchild (`spawnDepth` 2) |
| `-work-alpha` | `s-unfinished` | One subagent with `finished: false` |
| `-work-alpha` | `s-unknown-format` | An assistant line with no `usage` and `version` `9.0.0` |
| `-work-alpha` | `s-truncated` | Ends in half a JSON line |
| `-work-alpha` | `s-orphan` | A subagent whose `toolUseId` matches no parent call |
| `-work-alpha` | `s-resumed` | Starts by copying two messages of `s-solo` (same `message.id`) |
| `-work-alpha--claude-worktrees-feature-x` | `s-worktree` | Worktree slug, one subagent |

- [ ] **Step 1:** Write the generator and run it: `python -I scripts/gen_fixtures.py`.
- [ ] **Step 2:** `fixtures_smoke.rs::every_jsonl_line_is_json_except_truncated` and `::generator_is_deterministic` (re-run the generator into a temp dir and compare bytes; skip with a printed note if `python` is not on PATH).
- [ ] **Step 3:** README table above, with each fixture's expected key numbers (total tokens per session, flags).
- [ ] **Step 4:** Run tests, commit.

### Task 4 (T-4): Transcript discovery

**Files:** `src/discovery.rs`, tests in the same file and `tests/discovery.rs`.

**Interfaces:**
- `pub fn config_dir(env_value: Option<&OsStr>, home: Option<&Path>) -> Option<PathBuf>`: `CLAUDE_CONFIG_DIR` if set and non-empty, else `home/.claude`. The app passes `std::env::var_os("CLAUDE_CONFIG_DIR")` and `dirs::home_dir()`. Core never reads the environment itself.
- `pub fn discover(projects_dir: &Path) -> std::io::Result<Vec<Project>>`, sorted by slug, sessions sorted by id, subagents sorted by agent id.
- `pub struct Project { pub slug: String, pub parent_slug: String, pub worktree_branch: Option<String>, pub sessions: Vec<SessionFiles> }`
- `pub struct SessionFiles { pub session_id: String, pub transcript: PathBuf, pub size: u64, pub mtime_ms: i64, pub subagents: Vec<SubagentFiles> }`
- `pub struct SubagentFiles { pub agent_id: String, pub transcript: PathBuf, pub meta: Option<PathBuf>, pub size: u64, pub mtime_ms: i64 }`
- `pub fn split_worktree_slug(slug: &str) -> (&str, Option<&str>)`: splits on the **last** `--claude-worktrees-`.

- [ ] **Step 1:** Tests: `split_worktree_slug("-work-alpha--claude-worktrees-feature-x") == ("-work-alpha", Some("feature-x"))`, `split_worktree_slug("-work-alpha") == ("-work-alpha", None)`; `config_dir(Some("X"), Some(home)) == X`, `config_dir(Some(""), Some(home)) == home/.claude`, `config_dir(None, None) == None`; `discover(fixtures/claude/projects)` finds 2 projects, 11 sessions, `s-orchestrator` has 2 subagents each with a meta file, and the worktree project has `parent_slug == "-work-alpha"`.
- [ ] **Step 2:** Implement. A subagent `.jsonl` without a `.meta.json` keeps `meta: None`. Files that are not `*.jsonl` at session level are ignored.
- [ ] **Step 3:** Run tests, commit.

### Task 5 (T-5): Parser with format gating and line references

**Files:** `src/source.rs`, `src/time.rs`, `src/transcript.rs`, `src/parse/mod.rs`, `src/parse/raw.rs`, `src/parse/gate.rs`.

**Interfaces:**
- `source.rs`: `pub struct LineRef { pub file: Arc<str>, pub line: u32 }` (1-based). `pub enum SourceRole { Counted, SameMessage }`. `pub struct Source { pub at: LineRef, pub role: SourceRole }`. `pub struct Traced<T> { pub value: T, pub sources: Vec<Source> }`, with `Traced::sum(iter)` that adds values and concatenates sources.
- `time.rs`: `pub type Ts = i64` (ms since Unix epoch, UTC). `pub fn parse_ts(s: &str) -> Option<Ts>` (RFC 3339).
- `transcript.rs`:
  - `pub struct Transcript { pub file: Arc<str>, pub session_id: String, pub agent_id: Option<String>, pub versions: BTreeSet<String>, pub cwd: Option<String>, pub git_branch: Option<String>, pub events: Vec<Event>, pub ignored_line_types: BTreeMap<String, u32> }`
  - `pub enum Event { User(UserMsg), ToolResult(ToolResult), Response(Response) }`, in file order of each event's first line.
  - `pub struct At { pub line: LineRef, pub ts: Ts }`
  - `pub struct UserMsg { pub at: At, pub text: String, pub origin: Origin }`
  - `pub enum Origin { Human, Coordinator, TaskNotification { task_id: Option<String> }, Peer, Meta, Other(String) }`. Use `origin.kind` when present (`human`, `coordinator`, `task-notification`, `peer`, anything else is `Other`). Without it: text starting with `The coordinator sent a message while you were working:` is `Coordinator`, `<task-notification>` is `TaskNotification` with the `<task-id>` content, `isMeta: true` is `Meta`, else `Human`.
  - `pub struct Response { pub message_id: String, pub model: String, pub stop_reason: Option<String>, pub usage: Usage, pub lines: Vec<At>, pub tool_uses: Vec<ToolUse>, pub text: String }`. `lines` in file order; the last one is `Counted`, the rest `SameMessage`.
  - `pub struct Usage { pub input: u64, pub cache_read: u64, pub cache_write: u64, pub output: u64, pub thinking: Option<u64> }` (`cache_write` = `cache_creation_input_tokens`).
  - `pub struct ToolUse { pub id: String, pub name: String, pub input: serde_json::Value, pub at: At }`
  - `pub struct ToolResult { pub tool_use_id: String, pub at: At, pub is_error: bool, pub permission: Option<Permission>, pub agent: Option<AgentLaunch> }`
  - `pub enum Permission { Config, AskedUser }`: `AskedUser` when `permissionDecision.source` starts with `user`.
  - `pub struct AgentLaunch { pub agent_id: String, pub is_async: bool }` from `toolUseResult.agentId` / `isAsync`.
- `parse/mod.rs`: `pub enum ParseOutcome { Parsed(Transcript), Unparsed(Unparsed) }`, `pub struct Unparsed { pub file: Arc<str>, pub line: u32, pub version: Option<String>, pub reason: String }`, `pub fn parse_file(path: &Path) -> std::io::Result<ParseOutcome>`, `pub fn parse_str(file: Arc<str>, text: &str) -> ParseOutcome`, `pub fn parse_many(paths: &[PathBuf]) -> Vec<(PathBuf, std::io::Result<ParseOutcome>)>` (rayon, output in input order).

**Gating rules** (`gate.rs`), all deterministic:
1. A line that is not valid JSON: unparsed, reason `line N is not valid JSON`.
2. `user`, `assistant`, `system`, `attachment` are message lines. They must have `timestamp` (RFC 3339), `uuid` and `version`; otherwise unparsed with `missing <field>`.
3. `assistant` must have `message.id`, `message.model`, `message.content` (array) and `message.usage` with `input_tokens`, `output_tokens`, `cache_read_input_tokens`, `cache_creation_input_tokens` as integers.
4. `user` must have `message.content` as a string or an array. Each `tool_result` block needs `tool_use_id`.
5. A known metadata type (list in `gate.rs`: the 26 non-message types seen on 2.1.x, such as `api-request`, `last-prompt`, `queue-operation`, `custom-title`, `file-history-snapshot`) is ignored.
6. An unknown type that has both `uuid` and `message` looks like a conversation line: unparsed, `unknown line type "<t>"`. Any other unknown type is ignored and counted in `ignored_line_types`.
7. The version in "unparsed (version X)" is the offending line's `version`, else the last version seen in the file.

- [ ] **Step 1:** Tests in `parse/mod.rs`: `split_response_is_one_message` (fixture `s-orchestrator`: the 3-line response gives one `Response` with 3 `lines`), `growing_usage_takes_last_line`, `thinking_missing_is_none`, `model_from_message_not_meta`, `permission_asked_user`, `async_agent_launch`, `coordinator_origin_from_text`, `task_notification_id`, `unknown_format_is_unparsed` (`s-unknown-format`: version `9.0.0`, reason contains `usage`), `truncated_last_line_is_unparsed`, `unknown_metadata_type_is_ignored` (inline string), `unknown_conversation_type_is_unparsed` (inline string), `parse_many_keeps_order`.
- [ ] **Step 2:** Implement with `serde_json::Value` first, then typed extraction in `gate.rs`, so that missing fields become reasons, not serde errors.
- [ ] **Step 3:** Run tests, commit.

### Task 6 (T-6): Run assembly and sign-off state

**Files:** `src/run.rs`.

**Interfaces:**
- `pub struct AgentMeta { pub agent_type: String, pub description: String, pub tool_use_id: Option<String>, pub spawn_depth: u32, pub finished: Option<bool>, pub is_built_in: Option<bool> }`, `pub fn read_meta(path: &Path) -> Result<AgentMeta, String>`.
- `pub struct Agent { pub agent_id: Option<String> /* None for the top level */, pub agent_type: String /* "orchestrator" at top level */, pub transcript: Transcript, pub meta: Option<AgentMeta>, pub spawn: Option<Spawn>, pub brief: Option<UserMsg>, pub handbacks: Vec<ToolUse>, pub coordinator_messages: Vec<UserMsg>, pub children: Vec<usize> /* indices into Session::agents */, pub parent: Option<usize>, pub finished: bool }`
- `pub struct Spawn { pub tool_use: ToolUse /* in the parent */, pub subagent_type: String, pub description: String, pub prompt: String, pub background: bool }`
- `pub enum SessionStatus { AwaitingSignOff, Finished, Unparsed(Vec<Unparsed>) }`
- `pub struct Session { pub session_id: String, pub project: String /* parent slug */, pub worktree_branch: Option<String>, pub agents: Vec<Agent> /* [0] is the top level, then spawn order, depth first */, pub status: SessionStatus, pub orphans: Vec<usize> }`
- `pub fn assemble(files: &SessionFiles, project: &Project, parsed: &HashMap<PathBuf, ParseOutcome>, finished: &HashSet<String>) -> Session`
- `impl Session { pub fn is_run(&self) -> bool /* >= 1 subagent */; pub fn start(&self) -> Option<Ts>; pub fn end(&self) -> Option<Ts> }`

Rules: a subagent's parent is the agent whose transcript contains a `tool_use` with id = meta `toolUseId` (any depth). If none matches, the agent is kept with `parent: None` and listed in `orphans`. Brief = the child's first `User` event. Handbacks = the child's `SubagentHandback` tool uses. Coordinator messages = `User` events with `Origin::Coordinator`. A top-level session is `Finished` only if its id is in `finished` (the user's sign-off). Any unparsed file makes the whole session `Unparsed`. Responses with the same `message.id` in more than one file of the session count once, owned by the file whose copy has the earliest first line timestamp, ties broken by path.

- [ ] **Step 1:** Tests: `links_children_by_tool_use_id` (`s-orchestrator`: 2 children, types `code-reviewer` and `test-writer`, spawn names `Agent` and `Task`), `brief_is_first_user_line`, `handback_and_coordinator` (`s-background`), `nested_grandchild` (`s-nested`: depth order `[orchestrator, child, grandchild]`), `orphan_subagent_is_kept`, `unfinished_child` (`s-unfinished`), `never_finished_without_signoff` (empty set gives `AwaitingSignOff`), `signed_off_is_finished`, `unparsed_child_marks_session` (`s-unknown-format`), `solo_is_not_a_run`.
- [ ] **Step 2:** Implement. Commit.

### Task 7 (T-7): SQLite index, incremental

**Files:** `src/index/mod.rs`, `src/index/schema.rs`.

**Interfaces:**
- `pub fn default_index_path(cache_dir: &Path) -> PathBuf` → `cache_dir/micromanage/index.sqlite3`. The app supplies the OS cache dir.
- `pub struct Index { conn: rusqlite::Connection }`; `Index::open(path: &Path) -> Result<Index>`; `Index::open_in_memory()`.
- `pub fn update(&mut self, projects_dir: &Path, stop: &AtomicBool, progress: &dyn Fn(Progress)) -> Result<UpdateReport>`: discovers, parses changed files in parallel (size or mtime differ, or file new), and writes each file in its own transaction (D-8). Files that disappeared are removed. Stop between files keeps what is written.
- `pub struct Progress { pub done: usize, pub total: usize }`, `pub struct UpdateReport { pub parsed: usize, pub reused: usize, pub removed: usize, pub stopped: bool }`
- `pub fn sessions(&self) -> Result<Vec<Session>>` assembles from stored transcripts with the stored sign-off set.
- `pub fn awaiting_signoff(&self) -> Result<Vec<String>>`, `pub fn mark_finished(&mut self, ids: &[String], at: Ts) -> Result<()>`, `pub fn unmark_finished(&mut self, ids: &[String]) -> Result<()>`.
- `pub fn counts(&self) -> Result<Counts>` with `unparsed` and `files`.
- Global copy rule: a `message.id` already stored from another file with an earlier first-line timestamp (ties by path) is marked `copy_of` that file. Copies stay in the timeline but add no tokens.

Schema: `files(path PK, size, mtime_ms, kind, session_id, agent_id, status, unparsed_reason, unparsed_line, version, transcript_json)`, `messages(message_id, path, first_ts)`, `events(...)` for search (Task 13), `signoff(session_id PK, finished_at)`, `meta(key PK, value)` holding `schema_version`. A schema version change drops and rebuilds everything except `signoff`.

- [ ] **Step 1:** Tests: `first_update_parses_all`, `second_update_reuses_all`, `touching_a_file_reparses_only_it` (copy fixtures to a temp dir, append a line, bump mtime), `stop_keeps_finished_files` (stop flag set from the progress callback after 3 files; reopen; `reused == 3`), `signoff_survives_reopen`, `deleted_file_is_removed`, `message_copied_across_sessions_counts_once` (`s-resumed`), `unparsed_count`.
- [ ] **Step 2:** Implement. Commit.

### Task 8 (T-8): Time and token attribution

**Files:** `src/attribution.rs`.

**Interfaces:**
- `pub enum WaitKind { User, Coordinator, Permission, Subagent }`
- `pub enum Category { Model, Tool(String), Waiting(WaitKind), Other }`
- `pub struct Segment { pub start: Ts, pub end: Ts, pub category: Category, pub agent: usize, pub sources: Vec<Source> }`
- `pub struct TimeSplit { pub wall_ms: i64, pub model_ms: i64, pub tools_ms: BTreeMap<String, i64>, pub waiting_ms: BTreeMap<WaitKind, i64>, pub other_ms: i64 }` with `fn tools_total()` and `fn waiting_total()`. Invariant: model + tools + waiting + other == wall.
- `pub fn segments(session: &Session, agent: usize) -> Vec<Segment>`, `pub fn time_split(segments: &[Segment]) -> Traced<TimeSplit>`.
- `pub struct Tokens { pub input: u64, pub cache_read: u64, pub cache_write: u64, pub output: u64, pub thinking: Option<u64> /* None if any counted response lacked it */ , pub thinking_missing: u32 }` and `fn total()` = input + cache_read + cache_write + output.
- `pub fn agent_tokens(session: &Session, agent: usize) -> Traced<Tokens>`, `pub fn run_tokens(session: &Session) -> Traced<Tokens>`, `pub fn turn_tokens(session: &Session, agent: usize) -> Vec<Turn>` with `pub struct Turn { pub index: usize, pub start: Ts, pub opened_by: Origin, pub tokens: Traced<Tokens> }`. A turn starts at each `User` event (not a tool result) and at the first event.

**Time algorithm.** Take the agent's timeline points in file order: every line of every event (user lines, tool result lines, each assistant line). Each gap between consecutive points `[p_i, p_{i+1}]` gets one category:
1. If a tool call is open (its `tool_use` line is at or before `p_i` and its result after it): the category of the **earliest-started** open call. A foreground `Agent`/`Task` call is `Waiting(Subagent)` (D-4). A call whose result has `Permission::AskedUser` is `Waiting(Permission)`. Otherwise `Tool(name)`.
2. Else if `p_{i+1}` is an assistant line: `Model`.
3. Else if `p_i` ends a turn (an assistant line with `stop_reason` `end_turn`, or the result of a `SubagentHandback`) and `p_{i+1}` is a `User` event: waiting, by the next message's origin. `Coordinator` gives `Coordinator`. `TaskNotification` whose task id is a child agent's id gives `Subagent` (D-3). `Human` gives `User`. Anything else is `Other`.
4. Else `Other`.

Wall time is the first to the last point. Each segment's sources are its two boundary lines. Gaps with equal category merge into one segment.

- [ ] **Step 1:** Tests on inline transcripts (built with a small test helper that writes JSONL strings) and fixtures: `model_then_tool_then_model`, `parallel_tools_sum_to_wall_time`, `foreground_agent_is_waiting_on_subagent`, `background_wait_is_subagent` (`s-background`), `handback_then_coordinator_wait`, `permission_wait`, `end_turn_then_human_is_user_wait`, `split_sums_to_wall` (every fixture session and agent), `tokens_dedupe_by_message_id` (`s-orchestrator`: totals equal the README numbers), `thinking_is_part_of_output`, `thinking_missing_is_reported`, `turns_split_on_user_messages`.
- [ ] **Step 2:** Implement. Commit.

### Task 9 (T-9): Delegation detectors

**Files:** `src/detect.rs`.

**Interfaces:**
- `pub struct CallKey { pub tool: String, pub target: String }`, `pub fn call_key(tool_use: &ToolUse) -> Option<CallKey>`. Targets: `Read`/`Edit`/`Write`/`NotebookEdit` → `file_path`; `Grep` → `pattern` + `\u{1f}` + `path` + `\u{1f}` + `glob`; `Glob` → `pattern` + `\u{1f}` + `path`; `WebFetch` → `url`; `WebSearch` → `query`; `Bash`/`PowerShell` → `command`. Other tools have no key. File paths only replace `\` with `/`. Nothing else is normalised.
- `pub fn touched_file(tool_use: &ToolUse) -> Option<String>` for the file tools.
- `pub enum FlagKind { Rediscovery, SiblingOverlap, RepeatedWork }`
- `pub struct Flag { pub kind: FlagKind, pub agent: usize, pub call: ToolUse, pub other_agent: usize, pub other_call: ToolUse, pub key: String }`
- `pub fn detect(session: &Session) -> Vec<Flag>`, sorted by (agent, call time, kind).

Rules: **Rediscovery**: the child's call has a key in the read/search/fetch set (`Read`, `Grep`, `Glob`, `WebFetch`, `WebSearch`) equal to a parent call whose result came before the child's spawn `tool_use`. **Sibling overlap**: two children of the same parent make a call with an equal key, or touch the same file. One flag per pair of calls, on the later call. **Repeated work**: after the child's handback (or its foreground `Agent` result if it has no handback), the parent makes a call with a key equal to one of the child's calls; or the parent spawns the same `subagent_type` again with an identical `description` or an identical `prompt`. No other flags.

- [ ] **Step 1:** Tests: `rediscovery_found` (`s-orchestrator`), `sibling_overlap_found`, `repeated_work_after_handback`, `respawn_same_work` (`s-respawn`), `no_flags_for_solo`, `path_separators_match`, `different_grep_path_is_not_equal`, `call_after_spawn_is_not_rediscovery`.
- [ ] **Step 2:** Implement. Commit.

### Task 10 (T-10): Git version matching

**Files:** `src/version.rs`.

**Interfaces:**
- `pub enum DefVersion { Commit { hash: String, time: Ts }, Unknown(UnknownReason), BuiltIn }`
- `pub enum UnknownReason { NoRepo, NotCommitted, NoCommitBefore, DirtyAfterLastCommit }`
- `pub struct FileHistory { pub commits: Vec<(String, Ts)> /* newest first */, pub dirty: bool }`
- `pub fn file_history(repo_dir: &Path, rel_path: &str) -> FileHistory` runs `git -C <dir> log --format=%H %ct -- <path>` and `git -C <dir> status --porcelain -- <path>`. If git is missing or the dir is not a repo, `commits` is empty and the caller gets `NoRepo` (check with `git rev-parse --show-toplevel`).
- `pub fn match_version(history: &FileHistory, run_start: Ts) -> DefVersion`: newest commit with time ≤ run start. If `dirty` and run start is after the newest commit, `Unknown(DirtyAfterLastCommit)` (D-2).
- `pub struct VersionResolver` caching `FileHistory` per (repo, path). `pub fn agent_version(&mut self, cwd: &Path, agent_type: &str, built_in: bool, run_start: Ts) -> DefVersion` uses `.claude/agents/<type>.md`. `pub fn claude_md_version(&mut self, cwd: &Path, run_start: Ts) -> DefVersion`.
- `pub const MATCHING_NOTE: &str = "commit_time"` so the UI can say how versions were matched.

- [ ] **Step 1:** Tests create temp repos with `git init`, `git -c user.name=t -c user.email=t@t commit` and `GIT_COMMITTER_DATE`/`GIT_AUTHOR_DATE` set. `matches_commit_before_run`, `run_before_first_commit_is_unknown`, `dirty_file_makes_later_runs_unknown`, `dirty_file_keeps_earlier_runs_known`, `untracked_definition_is_not_committed`, `no_repo`, `built_in_agent`.
- [ ] **Step 2:** Implement. Commit.

### Task 11 (T-11): Agent-type history and before/after

**Files:** `src/history.rs`.

**Interfaces:**
- `pub enum AgentKey { Orchestrator { project: String }, Subagent { agent_type: String } }`
- `pub struct RunRow { pub session_id: String, pub agent: usize, pub key: AgentKey, pub start: Ts, pub wall_ms: i64, pub split: TimeSplit, pub tokens: Tokens, pub tool_counts: BTreeMap<String, u32>, pub model: String /* most used by responses, ties by name */, pub brief_chars: usize, pub project: String, pub version: DefVersion, pub sources: Vec<Source> }`
- `pub fn rows(sessions: &[Session], versions: &mut VersionResolver) -> Vec<RunRow>`: finished runs only (one row per agent: the orchestrator row plus one per subagent). Unparsed sessions give no rows.
- `pub fn keys(rows: &[RunRow]) -> Vec<(AgentKey, usize)>`, sorted by count desc then name.
- `pub struct Stats { pub n: usize, pub median: f64, pub p90: f64, pub min: f64, pub max: f64 }`, `pub fn stats(values: &[f64]) -> Option<Stats>`. Percentiles use the nearest-rank method on sorted values. Median of an even count is the mean of the two middle values.
- `pub struct WeekPoint { pub week_start: Ts /* Monday 00:00 UTC */, pub stats: Stats }`, `pub fn weekly_trend(rows: &[&RunRow], metric: Metric) -> Vec<WeekPoint>` (weeks with no runs are absent).
- `pub enum Metric { WallMs, TotalTokens, OutputTokens, ToolCalls }`
- `pub struct Comparison { pub a: Option<Stats>, pub b: Option<Stats>, pub unknown_runs: Vec<String> }`, `pub fn compare_versions(rows: &[&RunRow], a: &str, b: &str, metric: Metric) -> Comparison` (hash strings; numbers only, no verdict).

- [ ] **Step 1:** Tests: `stats_odd_even`, `p90_nearest_rank`, `rows_only_for_finished_runs`, `orchestrator_grouped_per_project` (worktree session groups under `-work-alpha`), `weekly_trend_skips_empty_weeks`, `compare_lists_unknown_runs`.
- [ ] **Step 2:** Implement. Commit.

### Task 12 (T-12): Event Deltas

**Files:** `src/deltas.rs`.

**Interfaces:**
- `pub enum AttrValue { Text(String), Bucket { index: u8 /* 0..=3 */, low: f64, high: f64 } }`
- `pub struct Delta { pub attribute: String, pub value: AttrValue, pub selected: u32, pub selected_total: u32, pub rest: u32, pub rest_total: u32 }` with `fn selected_share()` and `fn rest_share()`.
- `pub struct Quartiles { pub attribute: String, pub cuts: [f64; 3] }`
- `pub fn event_deltas(rows: &[&RunRow], selected: &HashSet<(String, usize)>) -> (Vec<Delta>, Vec<Quartiles>)`.

Attributes: `model`, `definition_version`, `project`, `brief_chars` (quartiles), and `tool_calls.<tool>` (quartiles, one per tool used in any row in view). Quartile cuts are nearest-rank 25th, 50th and 75th percentiles over all rows in view (D-7). Bucket i holds values in `(cut[i-1], cut[i]]`, with bucket 0 being `≤ cut[0]` and bucket 3 `> cut[2]`. Ranking: descending `|selected_share − rest_share|`, then attribute, then value. Pure counting.

- [ ] **Step 1:** Tests: `quartile_cuts_known_values` (1..=8 gives cuts [2, 4, 6]), `bucket_edges_inclusive_upper`, `over_represented_model_ranks_first`, `empty_selection_gives_no_deltas`, `ranking_is_deterministic` (shuffled input order, same output).
- [ ] **Step 2:** Implement. Commit.

### Task 13 (T-13): Search engine

**Files:** `src/search/mod.rs`, `src/search/query.rs`, an `events` table in the index.

**Interfaces:**
- Event rows written by the index for every parsed event: `events(id, session_id, agent_id, agent_type, project, kind /* user|tool_use|tool_result|response */, tool, target, model, origin, ts, file, line, text)`.
- Query grammar (`query.rs`): `query := clause*` (AND); `clause := ["NOT"] (field ":" value | value)`; `value := word | "quoted"`; a trailing `*` in a value is a prefix match. Fields: `agent_type`, `tool`, `kind`, `model`, `project`, `session`, `origin`, `target`, `text`. A bare value matches `text` or `target` as a substring (case-insensitive). Unknown field is an error naming the field.
- `pub fn parse_query(q: &str) -> Result<Query, QueryError>`, `pub struct SearchResult { pub rows: Vec<EventRow>, pub total: u64 }`, `Index::search(&self, q: &Query, range: Option<(Ts, Ts)>, limit: usize, offset: usize) -> Result<SearchResult>` (order by ts, then id), `Index::histogram(&self, q: &Query, range: Option<(Ts, Ts)>, buckets: usize) -> Result<Vec<(Ts, u64)>>`, `Index::field_counts(&self, q: &Query, field: &str, limit: usize) -> Result<Vec<(String, u64)>>` (count desc, then value).
- Every `EventRow` has `file` and `line`, which is the row expansion back to transcript lines.

- [ ] **Step 1:** Tests: `parse_field_and_bare`, `parse_not_and_quotes`, `unknown_field_errors`, `prefix_match`, `search_by_tool` (fixtures: `tool:Read` count equals README), `histogram_buckets_sum_to_total`, `field_counts_sorted`, `rows_point_to_lines` (the file and line of the first result contain the tool_use id).
- [ ] **Step 2:** Implement with parameterised SQL only (no string interpolation of values). Commit.

### Task 14 (T-14): Price table

**Files:** `src/prices.rs`, `crates/micromanage-core/prices.toml` (embedded with `include_str!`), `toml` crate.

**Interfaces:**
- `pub struct Price { pub input: f64, pub cache_read: f64, pub cache_write: f64, pub output: f64 }` in dollars per million tokens.
- `pub struct PriceTable { pub models: BTreeMap<String, Price>, pub note: String }`, `pub fn default_table() -> PriceTable`, `pub fn load(path: &Path) -> Result<PriceTable, String>` (a user file replaces the default entirely), `pub fn save(&self, path: &Path)`.
- `pub fn estimate(table: &PriceTable, model: &str, tokens: &Tokens) -> Option<f64>`: `None` when the model is not in the table. Thinking is not priced separately (it is part of output).
- Model lookup is exact, then by the longest table key that the model id starts with.

- [ ] **Step 1:** Tests: `estimate_known_model`, `unknown_model_is_none`, `prefix_lookup`, `thinking_not_double_priced`, `user_file_replaces_default`, `default_table_parses`.
- [ ] **Step 2:** Implement. The shipped values must be checked against published prices before they are trusted. If they can't be verified offline, ship them marked as sample values and record an open decision for the developer.
- [ ] **Step 3:** Commit.
