# Lifetime core implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Without those skills, do the tasks in order, one at a time, and stop at the end of each for review. Read `CLAUDE.md` first: its hard rules apply here.

**Goal:** Give core everything the Lifetime page needs for one agent: its steps, the context items at each step, and how far the cache reached.

**Architecture:** `context.rs` rebuilds the exact request behind each response from `api-request*` lines. `lifetime.rs` turns those requests into steps, items and cache reach. Both read the transcript file when asked and store nothing, so the index and startup do not change (D-25).

**Tech Stack:** Rust 2024, serde_json, sha2, Python 3 for fixtures

**Spec:** `docs/superpowers/specs/2026-12-23-lifetime-design.md`

**Covers:** T-49 (Task 1), T-50 (Tasks 2 and 3), T-51 (Tasks 4 to 6). The page, references, handoff and across-runs view get their own plans, because they build on the types this one creates.

## Global Constraints

- No AI calls, no network access. The same input gives the same output.
- `micromanage-core` depends on no UI crate. `bash scripts/check-deps.sh` passes.
- Every number and item keeps the transcript lines it came from.
- A step is never partly rebuilt. If any part is missing, the step is "not recorded".
- Sizes are Unicode characters. Never estimate tokens for an item.
- Never write "unused", "wasted" or "ignored" in code, comments or UI text.
- UI text goes in `docs/design/strings.yml`.
- Tests use synthetic, committed fixtures and never read the real `~/.claude`. Fixtures come from `scripts/gen_fixtures.py`; never edit the JSONL by hand.
- Before each commit: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
- Commit `Cargo.lock` with any dependency change, because CI uses `--locked`.

## Review Focus

1. **The file changed after it was indexed** (a chat still being written, or deleted). A half-written last line is skipped and a missing file returns an error; neither panics. Task 6.
2. **The same text sent twice,** such as "continue". It is two items, not one. Task 4.
3. **`preserve_order`.** The app build turns this `serde_json` feature on, and core alone does not. Hashes must match in both. Task 3.
4. **A step with no recorded request between recorded ones.** Items carry on across the gap instead of leaving and arriving again. Task 4.
5. **Hundreds of steps,** where each request repeats almost all of the one before. Memory must not grow with steps × messages of content. Task 6.

## Files

| File | Responsibility |
|---|---|
| `crates/micromanage-core/src/parse/gate.rs`, `transcript.rs`, `findings.rs`, `index/schema.rs` | Compactions from `compact_boundary` |
| `scripts/gen_fixtures.py` | Recorded-request fixtures |
| `crates/micromanage-core/tests/fixtures/claude/lifetime/` | Their output, apart from `projects/` so existing totals stay the same |
| `crates/micromanage-core/src/context.rs` | Lines → requests |
| `crates/micromanage-core/src/lifetime.rs` | Requests → steps, items, cache reach |
| `crates/micromanage-core/examples/lifetime_check.rs` | Developer check on a real folder, totals only |

---

### Task 1: Count compactions from `compact_boundary` (T-49)

**Files:**
- Modify: `crates/micromanage-core/src/parse/gate.rs`, `transcript.rs`, `findings.rs`, `index/schema.rs`
- Modify: `docs/design/strings.yml` (`inspect.compactions`)
- Test: `crates/micromanage-core/src/parse/mod.rs`, `crates/micromanage-core/src/findings/tests.rs`

**Interfaces:**
- Produces: `Transcript.compactions: Vec<At>`, replacing `Transcript.summaries: Vec<LineRef>`

`summary` lines no longer count. They become ordinary skipped metadata, as `KNOWN_METADATA` already lists them.

- [ ] **Step 1: Replace the test `result_text_and_untimed_summaries` with two**

`result_text_counts_characters` keeps the existing `chars == [2, 2]` assertions. The new one:

```rust
#[test]
fn compactions_come_from_boundary_lines_only() {
    let lines = r#"{"type":"summary","summary":"earlier work"}
{"type":"system","subtype":"compact_boundary","uuid":"a","timestamp":"2026-11-02T09:00:00Z","version":"2"}
{"type":"system","subtype":"turn_duration","uuid":"b","timestamp":"2026-11-02T09:00:01Z","version":"2"}"#;
    let ParseOutcome::Parsed(t) = parse_str("x".into(), lines) else { panic!() };
    assert_eq!(t.compactions.iter().map(|c| c.line.line).collect::<Vec<_>>(), [2]);
    assert!(t.events.is_empty());
}
```

- [ ] **Step 2: Run it.** `cargo test -p micromanage-core parse` fails to compile: no field `compactions`.
- [ ] **Step 3: Implement.** Record the line in `Builder::message_line` when the type is `system` and `subtype` is `compact_boundary`. Remove the `"summary"` arm. Set `SCHEMA_VERSION` to `7`. Update `findings.rs` and its test to `compactions`, keeping `Fact::Compactions(2)` and both source lines. Change the text to `"Context compactions · %{count}"`.
- [ ] **Step 4: Run** `cargo test --workspace`. All pass.
- [ ] **Step 5: Commit** as `Count compactions from compact_boundary lines (T-49)`.

---

### Task 2: Fixtures with recorded requests (T-50)

**Files:**
- Modify: `scripts/gen_fixtures.py`, `crates/micromanage-core/tests/fixtures_smoke.rs`, `crates/micromanage-core/tests/fixtures/README.md`
- Create (generated): `crates/micromanage-core/tests/fixtures/claude/lifetime/projects/-work-beta/`

**Interfaces:**
- Produces: the sessions below, with `message.id` = `"msg_" + key` so tests can name steps. Existing sessions keep their ids and bytes.

The generator writes three more line types:

```json
{"type":"api-request-shape","sessionId":"…","shapeHash":"…","timestamp":"…","version":"…","shape":{"system":[{"type":"text","text":"…"}],"tools":[{"name":"Read","input_schema":{}}]}}
{"type":"api-request-blob","sessionId":"…","hash":"…","message":{"role":"user","content":[{"type":"text","text":"…"}]}}
{"type":"api-request","sessionId":"…","id":"…","timestamp":"…","version":"…","querySource":"agent","shapeHash":"…","params":{"model":"…"},"base":"…","keep":3,"tail":["…"],"cacheControl":[{"path":["system",0],"value":{}},{"path":["messages",3,"content",0],"value":{}}]}
```

Subagent files also carry `agentId` on each. `base` is absent on the first request. A response's lines carry `requestRef`. A message hash is `sha256(json.dumps(m, separators=(",", ":"), ensure_ascii=False, sort_keys=True))`. The request line comes before its response.

| Session | Steps | What it pins |
|---|---|---|
| `l-short` | `a1`: Read and Grep in one response, written as assistant, result, assistant, result. `a2`: text only, after the user sends `continue`. `a3`: after a second `continue`. | A blob for the first prompt, with a reminder text block before the user's text. Two results merged into one user message. An interleaved response. The same text twice. |
| `l-cache` | `c1` to `c5`, each with one Read | `c2` and `c3` read exactly what the step before them ended at. `c4` has a new shape and reads 0. `c5` reads a number that matches no earlier step. |
| `l-leave` | `d1` to `d6`, each with one Read | `d4`'s request keeps 1 message and drops the rest, with no compaction. A `compact_boundary` line sits before `d6`, whose request has no base and starts from a summary message. |
| `l-gaps` | `g1` to `g5` | `g2` has no `requestRef`. `g3` names a request that does not exist. `g4`'s tail has a hash that resolves to nothing. `g5` is recorded, with `g1`'s request as its base. |
| `l-parent` | One Agent call to a `reviewer` subagent with 2 steps | A request chain in a subagent file |

- [ ] **Step 1: Extend `fixtures_smoke.rs`.** `generator_is_deterministic` compares both `projects` and `lifetime/projects`. A new test asserts that `lifetime/projects` has 6 `.jsonl` files and that every line is JSON.
- [ ] **Step 2: Run** `cargo test -p micromanage-core --test fixtures_smoke`. It fails because the folder is missing.
- [ ] **Step 3: Extend the generator** and run `python -I scripts/gen_fixtures.py`. `git status` shows no change under `claude/projects`.
- [ ] **Step 4: Run the smoke test again.** It passes.
- [ ] **Step 5: Document the sessions** in the fixtures README, then commit as `Add fixtures with recorded requests (T-50)`.

---

### Task 3: Rebuild the request behind each response (T-50)

**Files:**
- Create: `crates/micromanage-core/src/context.rs` with its tests
- Modify: `crates/micromanage-core/src/lib.rs`, both `Cargo.toml` files (`sha2 = "0.11"`), `Cargo.lock`
- Modify: `CLAUDE.md`, `docs/superpowers/specs/2026-12-20-micromanage-design.md`

**Interfaces:**
- Consumes: `LineRef`
- Produces:

```rust
pub fn message_hash(message: &serde_json::Value) -> String;

pub enum Role { User, Assistant, System }

/// One content block and the line it was read from (the blob's line for a blob).
pub struct Block { pub value: serde_json::Value, pub at: LineRef }

pub struct Message {
    pub hash: String,
    pub role: Role,
    /// String content becomes one text block.
    pub blocks: Vec<Block>,
    /// Assistant messages only: the response that produced it.
    pub message_id: Option<String>,
}

pub struct Shape { pub hash: String, pub system: Vec<Value>, pub tools: Vec<Value>, pub at: LineRef }

/// The last cache marker inside the messages.
pub struct Marker { pub message: usize, pub block: usize }

pub struct Request {
    pub id: String,
    pub at: LineRef,
    pub messages: Vec<Arc<Message>>,
    pub shape: Arc<Shape>,
    pub marker: Option<Marker>,
}

pub enum NotRecorded {
    /// The response names no request.
    NoReference,
    /// The request it names, or one that request builds on, is missing.
    NoRequest,
    NoMessage { hash: String },
    NoShape,
    /// A request line lacks a field this code relies on.
    UnknownFormat { line: LineRef, reason: String },
}

pub struct Requests { /* private */ }
impl Requests {
    pub fn read(file: Arc<str>, lines: &[String]) -> Requests;
    pub fn for_response(&self, message_id: &str) -> Result<&Request, NotRecorded>;
}
```

**Rules the signatures do not show**

- Request messages = the first `keep` of `base`'s messages, then `tail`. With no `base`, only `tail`. A `keep` larger than the base has is `UnknownFormat`.
- Look a hash up among blobs by their `hash` field first. Never recompute a blob's hash.
- Otherwise look among messages built from ordinary lines:
  1. An `assistant` line whose `message.id` equals that of the most recent assistant message adds its blocks to that message, **even when user lines came in between**, and does not end a run of user lines.
  2. An `assistant` line with a different id starts a new message and ends the run.
  3. Each `user` line is a candidate on its own, as written, and with string content also as `[{"type":"text","text":…}]`.
  4. Each run of user lines is also a candidate at every length from its start, with contents joined into one array.
- A blob with role `assistant` gets its `message_id` from the response that has one of its `tool_use` ids. Failing that, from the first response whose joined text is identical. Failing that, `None`.
- Hash the compact JSON with keys sorted at every level. Sort them in code: do not rely on `serde_json`'s map order.

- [ ] **Step 1: Write the hash test**

```rust
#[test]
fn hashes_match_values_computed_outside_rust() {
    let h = |s: &str| message_hash(&serde_json::from_str(s).unwrap());
    assert_eq!(h(r#"{"role":"user","content":"hi"}"#),
        "9017285104d1b249960a30732b8e92f6e2fb3acf8d8e4b2a16c116ad0c1ed211");
    assert_eq!(h(r#"{"role":"user","content":[{"type":"text","text":"hi"}]}"#),
        "da3ac0b4d79dbe28c3c6684e1e4d037992df0e519e410c56436a23ecadf5c3c1");
    assert_eq!(h(r#"{"role":"assistant","content":[{"type":"tool_use","name":"Read","id":"t1","input":{"z":1,"a":{"y":"🙂\n","b":[2,{"d":null,"c":true}]}}}]}"#),
        "3722e2339746730eb241fac6ecdd015d158d3884756b7fbd434e1d4decf948cc");
}
```

- [ ] **Step 2: Implement `message_hash`** and run the test **twice**: `cargo test -p micromanage-core hashes_match` (keys sorted by `serde_json`) and `cargo test --workspace hashes_match` (`preserve_order` on). Both pass. Before relying on this, break the sorting once and confirm that the workspace run fails.
- [ ] **Step 3: Write the rebuild tests** against the fixtures

| Test | Asserts |
|---|---|
| `rebuilds_every_recorded_step` | Every step of `l-short`, `l-cache`, `l-leave` and both files of `l-parent` is `Ok` |
| `merges_results_and_interleaved_lines` | `msg_a2`'s request has roles `[User, Assistant, User]`, its assistant message has 2 `tool_use` blocks and `message_id == "msg_a1"`, and the next user message starts with 2 `tool_result` blocks from 2 different lines |
| `blocks_keep_their_lines` | Each `tool_result` block's `at` is the line holding that `tool_use_id` |
| `gaps_say_why` | `g2` `NoReference`, `g3` `NoRequest`, `g4` `NoMessage`, `g5` `Ok` |
| `missing_keep_is_unknown_format` | An inline request line with a `base` and no `keep` gives `UnknownFormat` naming that line |
| `older_files_have_no_requests` | Every response in the existing `s-solo` fixture gives `NoReference` |
| `line_that_is_not_json_is_skipped` | `l-short` with a half line appended gives the same result |

- [ ] **Step 4: Run them, see them fail, implement `Requests`, run them again.** All pass.
- [ ] **Step 5: Correct the docs.** In `CLAUDE.md` and the 2026-12-20 spec, replace the claim that `api-request` lines do not give the system prompt or messages with: newer versions (seen in 2.1.317 and later) record both through `api-request`, `api-request-shape` and `api-request-blob`, and `context.rs` rebuilds them; older versions do not. Point to the Lifetime spec for the format.
- [ ] **Step 6: Run** the full checks and `bash scripts/check-deps.sh`, then commit as `Rebuild the exact request behind each response (T-50)`.

---

### Task 4: Steps and context items (T-51)

**Files:**
- Create: `crates/micromanage-core/src/lifetime.rs` with its tests
- Modify: `crates/micromanage-core/src/lib.rs`

**Interfaces:**
- Consumes: `Requests`, `Request`, `NotRecorded`; `Transcript`, `ToolUse`, `Usage`, `Origin`, `At`; `Traced`
- Produces (step numbers start at 0 in core; the app shows them from 1):

```rust
pub struct Lifetime { pub steps: Vec<Step>, pub items: Vec<Item> }

pub struct Step {
    pub message_id: String,
    pub model: String,
    /// First and last line of the response.
    pub start: At,
    pub end: At,
    pub text: String,
    pub tool_uses: Vec<ToolUse>,
    pub usage: Traced<Usage>,
    /// Compactions between the previous step and this one.
    pub compactions: Vec<At>,
    pub context: Result<StepContext, NotRecorded>,
}

pub struct StepContext {
    /// Indices into `Lifetime::items`, in prompt order: system, tools, messages.
    pub items: Vec<usize>,
    /// Those not in the previous recorded step's context.
    pub new: Vec<usize>,
    pub chars: Traced<u64>,
    /// The item holding the last cache marker.
    pub marker: Option<usize>,
}

pub enum ItemKind {
    System,
    Tools,
    /// A system block that adds or removes tools partway.
    ToolChange,
    ToolResult { tool_use_id: String, name: String },
    Message(Origin),
    /// Text Claude Code added that matches no inbound message.
    Note,
    /// What the agent wrote at a step. `None` when the step is not known.
    Output { step: Option<usize> },
}

pub struct Item {
    pub kind: ItemKind,
    pub chars: u64,
    /// Images and other parts that have no characters to count.
    pub other_parts: u32,
    /// Thinking blocks with no text, which `chars` cannot include.
    pub empty_thinking: u32,
    pub first: usize,
    /// The last recorded step that contains it.
    pub last: usize,
    /// The first recorded step after `last` without it.
    pub left: Option<usize>,
    pub sources: Vec<Source>,
}

pub fn build(transcript: &Transcript, requests: &Requests) -> Lifetime;
```

**Rules the signatures do not show**

- A step is a response whose model is not `<synthetic>`.
- System is one item per distinct `shape.system`, and Tools one per distinct `shape.tools`. If only one of them changes, only that one leaves and arrives. Their size is the text of the system blocks, and the compact JSON of the tools.
- Items are made from blocks, not messages, because a message can be merged differently from one request to the next. A block is the same item as in the previous recorded step when these match:
  - tool result: `tool_use_id` and content
  - assistant message: its `message_id`. All its blocks are one Output item.
  - any other block: role and content, paired in order, so equal texts stay separate items
- An assistant message without a `message_id` is matched by content and becomes `Output { step: None }`.
- A text block is `Message(origin)` when it equals a `UserMsg::text` of the transcript, and `Note` otherwise.
- An item that comes back after leaving is a new item.
- Unrecorded steps change nothing: they never set `left`, and `new` compares with the last recorded step.
- Output size counts text, non-empty thinking and the compact JSON of each tool input.

- [ ] **Step 1: Write the failing tests**

| Test | Asserts |
|---|---|
| `items_arrive_one_step_after_the_call` | In `l-short`, the Read and Grep results have `first == 1`, the Output of step 0 has `first == 1`, and each result's source is its own line |
| `same_text_twice_is_two_items` | `l-short` has two `Message(Human)` items of 8 characters (`continue`), with `first` 1 and 2 |
| `reminder_is_a_note_and_prompt_is_a_message` | The two blocks of the first prompt's blob become `Note` and `Message(Human)` |
| `changed_tools_replace_only_the_tools` | In `l-cache` (`c4` changes the tools only), there are 2 Tools items, the first with `left == Some(3)`, and 1 System item |
| `items_leave_without_a_compaction` | In `l-leave`, the result of `d1` has `last == 2` and `left == Some(3)`, and step 3 has no compaction |
| `compaction_is_on_the_step_after_it` | In `l-leave`, only step 5 has a compaction, and its earlier messages have `left == Some(5)` |
| `gaps_do_not_end_items` | In `l-gaps`, the first prompt has `first == 0`, `last == 4`, `left == None`, and steps 1 to 3 are `Err` |
| `sizes_add_up` | For every recorded step in every session, `chars` equals the sum over its `items` |
| `older_run_has_steps_without_context` | `s-solo` has 3 steps, all `Err(NoReference)`, with usage, and no items |
| `same_input_same_output` | Building twice gives equal values |

- [ ] **Step 2: Run** `cargo test -p micromanage-core lifetime`. It fails to compile.
- [ ] **Step 3: Implement `build`.** Run the tests again. All pass.
- [ ] **Step 4: Commit** as `Turn requests into steps and context items (T-51)`.

---

### Task 5: Cache reach (T-51)

**Files:**
- Modify: `crates/micromanage-core/src/lifetime.rs` and its tests

**Interfaces:**
- Produces: `Step.cache: CacheReach`

```rust
pub struct CacheReach {
    /// Tokens read from the cache. Known for older runs too.
    pub read: u64,
    /// input + cache_read + cache_write.
    pub prompt: u64,
    pub reach: Reach,
    /// It read less than the previous step's cache ended at.
    pub cut: bool,
    /// The system prompt or tools differ from the previous recorded step's.
    pub shape_changed: bool,
    /// This step's usage line, and the matched step's.
    pub sources: Vec<Source>,
}

pub enum Reach {
    Nothing,
    /// Ended exactly where `step`'s cache ended. `item` is that step's marker item.
    Through { step: usize, item: Option<usize> },
    /// The token count matches no earlier step.
    Unknown,
}
```

A step's cache ends at `cache_read + cache_write`. `Through` takes the latest earlier step with that end. Use no tolerance: a near match is `Unknown`. The first step is `Nothing` or `Unknown`, and never `cut`.

- [ ] **Step 1: Write the failing tests**

| Test | Asserts |
|---|---|
| `cache_reaches_the_previous_step` | `c2` is `Through { step: 0, .. }`, `c3` is `Through { step: 1, .. }`, `item` equals that step's `marker`, and neither is cut |
| `cache_cut_to_nothing` | `c4` is `Nothing`, `cut`, `shape_changed` |
| `no_match_is_unknown` | `c5` is `Unknown` and keeps its `read` count |
| `older_runs_keep_cache_counts` | `s-solo` steps have the `read` and `prompt` of their usage. `Through` has `item: None`. |

- [ ] **Step 2: Run, implement, run again.** All pass.
- [ ] **Step 3: Commit** as `Work out how far the cache reached at each step (T-51)`.

---

### Task 6: Load one agent, and check against a real folder (T-51)

**Files:**
- Modify: `crates/micromanage-core/src/lifetime.rs` and its tests
- Create: `crates/micromanage-core/examples/lifetime_check.rs`
- Modify: `README.md` if it lists the developer examples

**Interfaces:**
- Consumes: `Session`, `source::read_lines`
- Produces: `pub fn load(session: &Session, agent: usize) -> std::io::Result<Lifetime>`, the only call the app needs

`load` reads `session.agents[agent].transcript.file`. Steps come from the indexed transcript, so lines added since then add no steps.

- [ ] **Step 1: Write the failing tests**

| Test | Asserts |
|---|---|
| `loads_main_agent_and_subagent` | Both agents of `l-parent` load, with every step recorded |
| `grown_file_adds_no_steps` | Copy `l-short` to a temp folder, index it, then append a whole response and a half line: the result is unchanged |
| `deleted_file_is_an_error` | The same copy, deleted, returns `Err` |

- [ ] **Step 2: Run, implement, run again.** All pass.
- [ ] **Step 3: Write `lifetime_check`,** in the style of `index_bench.rs`: `-- <projects_dir> <db_path>`. It loads every agent of every session and prints totals only, never transcript text: agents; steps recorded and not recorded by reason; cache reach by kind; items that left without a compaction; the slowest load and its step count; and the largest total of item characters held by one lifetime.
- [ ] **Step 4: Ask the developer to run it** on their own folder in a release build. The sample from 2026-12-23 gives the expected shape, though the exact counts will have grown:

| Total | Expected |
|---|---|
| Steps whose named request does not rebuild | 0 |
| Steps with no recorded request, in files that have some | about 5% |
| Cache reach known (`Through` or `Nothing`) | about 98% |
| Slowest single load | under 1 second |

Stop and report if the first row is not 0 or a load takes longer than 1 second. Do not adjust the rules to fit.

- [ ] **Step 5: Run the full checks and commit** as `Load one agent's lifetime (T-51)`.
