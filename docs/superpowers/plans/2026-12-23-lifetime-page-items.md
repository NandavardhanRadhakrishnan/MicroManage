# Lifetime page: Items view and step card, implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Without those skills, do the tasks in order, one at a time, and stop at the end of each for review. Read `CLAUDE.md` first: its hard rules apply here.

**Goal:** Clicking an agent's name on the run timeline opens a page with that agent's context items per step and a card for the selected step.

**Architecture:** A new core module, `lifetime_page.rs`, turns a `Lifetime` into everything the page prints: named rows, calls per step, header facts and states. The app loads it on a background thread and only places it. The page is an entity on the shell's stack, like `RunView` and `Inspector`.

**Tech Stack:** Rust 2024, GPUI, gpui-component, rust-i18n, Python 3 for one fixture option

**Spec:** `docs/superpowers/specs/2026-12-23-lifetime-design.md`. Design: `docs/design/lifetime.md`, images `docs/design/lifetime/10-lifetime-items.png` and `13c-not-recorded.png`.

**Covers:** T-52 only.

## Not in this plan

| Left out | Task |
|---|---|
| Stacked and its toggle, the S key, the continuous axis above 40 steps | T-53 |
| ◇ marks, pale bars, "Blue ◇ is a hint", marked lines in an opened item | T-55 |
| Handoff rows in the step card, the handoff view, the B key | T-56 |
| Flag bar, flag stepper, `[` and `]`, removing the inspector | T-57 |

Do not draw disabled controls or empty legends for these.

## Decisions made here

The design leaves these open or contradicts the spec:

1. **More steps than fit scroll sideways.** A column is never narrower than 64 px. This also applies above 40 steps until T-53 replaces it, so long agents work from the start.
2. **Notes are named by their own first line,** without a leading `<system-reminder>`. The mockup's names ("CLAUDE.md", "Git status") would need guessing.
3. **Prompt lists every item in prompt order** with its first 240 characters. A click opens the item's transcript line, which holds the full text.
4. **The compaction notice does not give a summary's size.** Nothing in the parsed data says which item is the summary.
5. **Notices about one step sit at the top of the step card.** Notices about the whole agent sit under the header.
6. **The inspector opens from a button in the Lifetime header** of a subagent, as well as from Findings.
7. **An agent opens at step 1,** or where it was last left.

## Global Constraints

- No AI calls, no network access. The same input gives the same output.
- The app computes no metric. Counts, sums, orders and names come from core. Turning a value into pixels is fine.
- `micromanage-core` depends on no UI crate. `bash scripts/check-deps.sh` passes.
- Every number on the page opens its transcript lines with `widgets::number`.
- Never write "unused", "wasted" or "ignored" in code, comments or UI text.
- Never infer liveness. "Has not finished" comes only from the subagent's meta file.
- UI text goes in `docs/design/strings.yml`. Colours and text sizes go only in `theme.rs`.
- Steps are 0-based in code and 1-based on screen.
- Tests use committed fixtures and never read the real `~/.claude`.
- Before each commit: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.

## Review Focus

1. **The transcript was deleted or moved after indexing.** The page says it could not be read, and Esc still goes back. Task 3.
2. **An agent with no steps,** such as one stopped before its first response. The page says so and J, K and the buttons do nothing. Tasks 2 and 3.
3. **Only some steps are recorded.** Recorded steps look normal, the others are dashed, and no count for a gap reads as zero. Tasks 1 and 5.
4. **Show in timeline after going through the inspector.** It returns to the run already open, with its zoom, and never to the Lifetime page. Task 3.
5. **A long agent** (400 steps, 800 items). Only visible rows and columns are painted, and scrolling stays smooth. Tasks 4 and 6.

## Files

| File | Responsibility |
|---|---|
| `crates/micromanage-core/src/lifetime.rs` | Adds item previews, message lines and spans |
| `crates/micromanage-core/src/lifetime_page.rs` (new) | `Lifetime` + `Session` → rows, names, step facts, header facts |
| `crates/micromanage-app/src/lifetime_view.rs` (new) | The entity: loading, selection, header, notices for the agent, panes |
| `crates/micromanage-app/src/lifetime_items.rs` (new) | The Items panel: columns, rows, bars, legend |
| `crates/micromanage-app/src/lifetime_step.rs` (new) | The step card, its notices, the prompt list and output pane |
| `crates/micromanage-app/src/nav.rs`, `shell.rs` | `Page::Lifetime`, Show in timeline, keys |
| `crates/micromanage-app/src/run_view.rs`, `inspector.rs` | Entry point, Show in timeline |
| `crates/micromanage-app/src/theme.rs`, `format.rs`, `pane.rs` | Two colours, middle shortening, two separators |
| `docs/design/strings.yml`, `interactions.md`, `widgets.md` | Text and behaviour |
| `scripts/gen_fixtures.py` | `--long N DIR`, for manual checks only |

---

### Task 1: Item previews and spans (core)

**Files:**
- Modify: `crates/micromanage-core/src/lifetime.rs` and its tests

**Interfaces:**
- Produces:

```rust
// Added to Item (and carried through Unit)
/// The first 240 characters of its first part that has text.
pub preview: String,
/// For `Message`: the line of the inbound message with this text.
pub message: Option<LineRef>,

/// Steps in a row in which an item is known, or not known, to be in the context.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub steps: std::ops::Range<usize>,
    pub recorded: bool,
}

impl Lifetime {
    /// From the item's first step to the step it left at, or the last step.
    pub fn spans(&self, item: usize) -> Vec<Span>;
}
```

**Rules**

- A preview covers only text that `chars` counts: text, thinking, a tool input's compact JSON, the tools' compact JSON. With none, it is empty.
- `Lookup.origins` maps text to `&UserMsg` instead of `&Origin`, so `message` is that message's `at.line`.
- A span is `recorded` when its steps' `context` is `Ok`. Neighbouring steps with the same state form one span.

- [ ] **Step 1: Write the failing tests**

| Test | Asserts |
|---|---|
| `previews_are_the_first_counted_text` | In `l-short`: System is `Review files`, the note is `Reminder`, the first Read result is `result a1`. Tools starts with `[{`. |
| `a_preview_is_at_most_240_characters` | The private helper `preview(text: &str) -> String` gives 240 `é` for 300 `é`, and returns shorter text unchanged |
| `a_message_keeps_its_own_line` | In `l-short`, the first `Message(Human)` item's `message` is the `at.line` of the transcript's first user message |
| `spans_show_gaps` | In `l-gaps`, the first prompt gives `0..1` recorded, `1..4` not, `4..5` recorded |
| `a_span_stops_where_the_item_left` | In `l-leave`, the result of `d1` gives only `1..3`, recorded |
| `an_open_end_is_not_recorded` | `l-gaps` with `steps[4].context` set to `Err(NoReference)` and the prompt's `last` set to 0 gives `0..1` recorded, `1..5` not |

- [ ] **Step 2: Run** `cargo test -p micromanage-core lifetime`. It fails to compile.
- [ ] **Step 3: Implement.** Run again. All pass, including the existing lifetime tests.
- [ ] **Step 4: Commit** as `Give context items a preview and spans (T-52)`.

---

### Task 2: Everything the page prints (core)

**Files:**
- Create: `crates/micromanage-core/src/lifetime_page.rs`
- Modify: `crates/micromanage-core/src/lib.rs`

**Interfaces:**
- Consumes: `lifetime::{load, Lifetime, Span}`, `breakdown::{Call, call_target}`, `run::Session`
- Produces:

```rust
pub struct LifetimePage {
    pub life: Lifetime,
    /// In order of arrival. When any step is recorded, `rows[i]` is `life.items[i]`.
    pub rows: Vec<Row>,
    pub recorded: Recorded,
    /// One per `life.steps`.
    pub steps: Vec<StepFacts>,
    /// The largest `StepContext::chars`. `None` when nothing is recorded.
    pub peak: Option<Traced<u64>>,
    pub calls: Traced<usize>,
    pub spawned_at: Option<SpawnedAt>,
    pub handbacks: Traced<usize>,
    pub unfinished: Option<Unfinished>,
}

pub struct Row {
    pub kind: Kind,
    pub name: Name,
    pub chars: u64,
    pub other_parts: u32,
    pub empty_thinking: u32,
    pub preview: String,
    pub first: usize,
    pub spans: Vec<Span>,
    pub sources: Vec<Source>,
}

/// Decides the colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind { System, Tools, Message, Output, Result, Handback, Note }

#[derive(Debug, Clone, PartialEq)]
pub enum Name {
    System,
    Tools,
    Call { tool: String, target: String },
    /// Indices into `Session::agents`.
    Brief { from: usize },
    FollowUp { from: usize },
    Handback { from: usize },
    Started { agent: usize },
    User,
    Output { step: Option<usize> },
    /// Its first line that is not blank. Empty when it has no text.
    Text(String),
}

pub enum Recorded {
    Every,
    Some,
    /// `version` wrote no requests. `None` when requests are named but missing.
    Nothing { version: Option<String> },
}

pub struct StepFacts {
    pub calls: Vec<Call>,
    /// Indices into `rows`. `None` when the step's own request is not recorded
    /// but another step's is.
    pub new: Option<Vec<usize>>,
    /// Items whose `left` is this step, and their characters.
    pub left: Option<Left>,
}
pub struct Left { pub items: usize, pub chars: Traced<u64> }

pub struct SpawnedAt { pub agent: usize, pub step: usize, pub source: Source }

pub struct Unfinished {
    pub last: LineRef,
    /// The last step, when one of its calls has no result.
    pub open_call: Option<usize>,
}

pub fn load_page(session: &Session, agent: usize) -> std::io::Result<LifetimePage>;

impl LifetimePage {
    /// Row indices, largest first. Equal sizes keep their order of arrival.
    pub fn by_size(&self) -> Vec<usize>;
}
```

All types derive `Debug` and `PartialEq`.

**Names and kinds**

| Item | Kind | Name |
|---|---|---|
| System, Tools | System, Tools | the same |
| Result of an `Agent` or `Task` call, `is_async` false | Handback | `Handback`, when `agent_id` is in the session |
| The same, `is_async` true | Started (its own colour, `k-start`) | `Started` |
| Any other tool result, or an agent not in the session | Result | `Call` with `call_target`. An unknown call has an empty target. |
| `Message` whose `message` is the agent's `brief` line, in a subagent with a parent | Message | `Brief` |
| `Message(Coordinator)` otherwise, with a parent | Message | `FollowUp` |
| `Message(TaskNotification)` with `task_id` of an agent in the session | Handback | `Handback` |
| `Message(Human)` in the main agent | Message | `User` |
| `Message(Meta)`, `Note`, `ToolChange`, other task notifications | Note | `Text` |
| Any other `Message` | Message | `Text` |
| Output | Output | the same |

`Text` drops one leading `<system-reminder>` before it takes the first line.

**When no step is recorded,** rows come from the transcript, because older runs still show when results and messages arrived:

- one row per tool result (its `chars`) and per inbound message (its text's characters), named as above
- `first` is the first step whose `start.line` is after the row's line. A row after the last step is left out, since no step received it.
- spans are `first..first + 1` recorded, then the rest not recorded
- outputs, the system prompt and the tools are not listed. The page says so.
- `StepFacts::new` lists the rows that arrive at the step

**Other rules**

- `version` is `Transcript::version_of` for the first step's line when every step is `NoReference`. An agent with no steps is `Recorded::Every`.
- `spawned_at` is the parent's step, counted without `<synthetic>` responses, that made the spawn call.
- `handbacks` counts `Agent::handbacks`. With none, a finished subagent has 1, sourced from its last event line, as `Lane::handback` does.
- `unfinished` is only for a subagent whose `finished` is false.
- `Call::from_use` needs an end for a call without a result: use the transcript's last timestamp.

- [ ] **Step 1: Write the failing tests** in `lifetime_page.rs`. Index the fixtures in memory, as `lifetime.rs`'s `indexed` does.

| Test | Asserts |
|---|---|
| `rows_match_items` | For every lifetime fixture agent, `rows.len() == life.items.len()`, with the same `chars` and `first` |
| `a_subagent_names_its_brief` | `l-parent` agent 1 has one `Brief { from: 0 }` row, `spawned_at` agent 0 step 0, 1 handback, and is not unfinished |
| `the_main_agent_names_the_user` | `l-short` has `User`, `Call { tool: "Read", target: "demo.rs" }`, and `Text("Reminder")` of kind Note |
| `a_foreground_result_is_a_handback` | `s-orchestrator` agent 0 has a row named `Handback` of kind Handback |
| `a_background_agent_starts_then_hands_back` | `s-background` agent 0 has one `Started { agent: 1 }`, then two `Handback { from: 1 }`. Agent 1 has a `FollowUp { from: 0 }`. |
| `an_older_run_lists_what_the_transcript_shows` | `s-solo` is `Nothing { version: Some(_) }`, has no Output, System or Tools row, and each row's first span is one recorded step |
| `a_gap_has_no_new_list` | `l-gaps` steps 1 to 3 have `new == None`, steps 0 and 4 have `Some`, and `recorded` is `Some` |
| `left_adds_up` | `l-leave` step 5: `left.items` equals the number of items with `left == Some(5)`, and `chars` is their sum |
| `unfinished_comes_from_the_meta` | `s-unfinished` agent 1 has `last` on line 3 and `open_call == None`, because its Glob call has a result. That result has no row, because no step received it. Agent 0 is never unfinished. |
| `an_open_call_is_reported` | A copy of `s-unfinished` in a temp folder, with line 3 of the subagent's file removed, gives `open_call == Some(0)` |
| `size_order_is_stable` | `by_size` of `l-short` never increases in `chars`, and equal sizes keep ascending indices |
| `a_reminder_tag_is_not_a_name` | Text `<system-reminder>\n\nCodebase notes` is named `Codebase notes`. Only spaces give an empty name. |
| `an_agent_without_steps_loads` | A copy of `l-short` cut after its first `user` line, in a temp folder, loads with 0 steps and 0 rows |

- [ ] **Step 2: Run** `cargo test -p micromanage-core lifetime_page`. It fails to compile.
- [ ] **Step 3: Implement.** Run again. All pass.
- [ ] **Step 4: Run** `bash scripts/check-deps.sh`. It passes.
- [ ] **Step 5: Commit** as `Name context items and gather the facts of the Lifetime page (T-52)`.

---

### Task 3: The page, its header and how it opens (app)

**Files:**
- Create: `crates/micromanage-app/src/lifetime_view.rs`
- Modify: `nav.rs`, `shell.rs`, `run_view.rs:1350-1362`, `inspector.rs`, `main.rs`, `docs/design/strings.yml`

**Interfaces:**
- Consumes: `lifetime_page::{load_page, LifetimePage}`, `breakdown::breakdown`, `run_view::lane_name`
- Produces:

```rust
// nav.rs
Page::Lifetime { session_id: String, title: String, agent: usize, step: Option<usize> }
NavEvent::Timeline { session_id: String, title: String, agent: usize }
/// Back to the open run with this agent selected, or a new run page.
pub fn show_in_timeline(session_id: String, title: String, agent: usize, cx: &mut App);

// lifetime_view.rs
pub struct Data { pub session: Session, pub run: RunBreakdown, pub page: LifetimePage, pub agent: usize }
impl Data {
    /// `Ok(None)` when the session or agent is not there.
    pub fn load(session: Session, agent: usize) -> std::io::Result<Option<Data>>;
    pub fn agent_name(&self, agent: usize) -> String;
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Order { #[default] Arrival, Size }

pub struct LifetimeView { /* data, step: usize, item: Option<usize>, order: Order, ... */ }
impl LifetimeView {
    pub fn new(index: Option<Arc<Mutex<Index>>>, session_id: String, title: String,
               agent: usize, step: Option<usize>, cx: &mut Context<Self>) -> Self;
    pub fn step_by(&mut self, by: isize, cx: &mut Context<Self>);
    pub fn select_step(&mut self, step: usize, cx: &mut Context<Self>);
    /// Selects the row and its arrival step. The selected row again clears it.
    pub fn select_item(&mut self, row: usize, cx: &mut Context<Self>);
    /// Esc: closes the pane, then clears the item. False when neither is there.
    pub fn close(&mut self, cx: &mut Context<Self>) -> bool;
}

// run_view.rs
pub fn select_agent(&mut self, agent: usize, cx: &mut Context<Self>);

// shell.rs, pure, so it can be tested
/// The newest stacked run of this session. `runs[i]` is the session id of
/// stack entry `i` when it is a run.
fn open_run_at(runs: &[Option<&str>], session_id: &str) -> Option<usize>;
```

**Behaviour**

- **Opening:** the name of any agent on the timeline, the main agent included, selects it there and opens `Page::Lifetime`. It no longer opens the inspector.
- **Loading** follows `Inspector::new`: the index lock is held only to read the session, and `load_page` and `breakdown` run after it is released, all on the background executor.
- **Header:**
  - breadcrumb: Runs / the run's title / the parent / this agent. The main agent has no parent part. The title shortens first. Runs opens the tab, the title does what Show in timeline does, and the parent opens its Lifetime at `spawned_at.step`.
  - facts, in this order: short model names, `life.f_steps`, `run.calls`, `time.wall`, `life.f_spawned` or `life.f_main`, handbacks when not 0, `life.f_peak` when known
  - buttons: Delegation inspector (subagents only, `Page::Inspector(id, agent, None)`), Show in timeline
- **Show in timeline** cuts the stack back to the session's open run and calls `select_agent`, which keeps the zoom. With no open run it pushes one. The inspector uses the same call, so `Inspector::from_run` goes.
- **Failures:** a missing session or agent shows `run.missing`, a failed read shows `life.read_failed`, and an agent with no steps shows its header and `life.no_steps`. Esc goes back from each.
- **Agent notices** under the header, in the style of `13c-not-recorded.png`: not recorded when `Recorded::Nothing` (`nr_body` with a version, `nr_body_missing` without one), then not finished (`unf_title`, `unf_line`, and `unf_call` when `open_call` is set). The line number opens that line.
- **Selection memory:** a GPUI global keyed by `(session_id, agent)` keeps the step and item. A `step` argument wins over it and clears the item. Both are clamped to the loaded data.
- **Keys:** J and K call `step_by`, which stops at both ends. Esc calls `close` first. Backspace, bound to a new `PopPage` action in `NOT_TYPING`, always goes back one page and does nothing on a bare tab.
- **Shortcuts panel:** title `life.title`, with J K, O, Esc and Backspace.

Until Tasks 4 and 5, the body is an empty panel.

**Strings** (add under `life:` unless noted)

| Key | Text |
|---|---|
| `nr_title` (change) | Prompt and context were not recorded for this run |
| `nr_body` (change) | Claude Code %{version} did not write them. Steps, calls, token counts, messages and tool results come from the transcript and are exact. |
| `nr_body_missing` | The requests these steps name are not in this file. Steps, calls, token counts, messages and tool results come from the transcript and are exact. |
| `unf_line` | The transcript stops at line %{line}. |
| `unf_call` | Step %{step} made a call that has no result. |
| `no_steps` | This agent has no steps. |
| `read_failed` | The transcript could not be read: %{detail} |
| `shortcuts.steps` | Next, previous step |
| `shortcuts.open_item` | Open the selected item's line |
| `shortcuts.page_back` | Back to the previous page |
| `keys.page_back` | Backspace |

Remove `unf_body`, which `unf_line` and `unf_call` replace.

- [ ] **Step 1: Write the failing tests**

| Test | Asserts |
|---|---|
| `loads_the_main_agent_and_a_subagent` | `Data::load` on `l-parent` gives data for agents 0 and 1 and `None` for 2 |
| `a_deleted_transcript_is_an_error` | With the file removed after indexing, `load` is `Err` |
| `finds_the_newest_open_run_of_the_session` | `open_run_at(&[Some("a"), None, Some("a"), None], "a") == Some(2)`, and `None` for `"b"` |
| `steps_stop_at_both_ends` | A pure helper `moved(step, by, count)`: `(0, -1, 3)` is 0, `(2, 1, 3)` is 2, `(0, 1, 0)` is 0 |

- [ ] **Step 2: Run** `cargo test -p micromanage-app lifetime`. It fails to compile.
- [ ] **Step 3: Implement.** Run the workspace tests. All pass.
- [ ] **Step 4: Run** `cargo run -p micromanage-app -- --smoke`. It exits with 0.
- [ ] **Step 5: Commit** as `Open an agent's Lifetime page from the timeline (T-52)`.

---

### Task 4: The Items panel (app)

**Files:**
- Create: `crates/micromanage-app/src/lifetime_items.rs`
- Modify: `lifetime_view.rs`, `theme.rs`, `format.rs`, `docs/design/strings.yml`

**Interfaces:**
- Consumes: `LifetimeView`, `LifetimePage`
- Produces:

```rust
// format.rs
/// At most `max` characters, with "…" in the middle.
pub fn middle(text: &str, max: usize) -> String;

// theme.rs, in Tokens
pub k_sys: Rgba,    // light a9a59a, dark 6b706d
pub k_tools: Rgba,  // light cbc7bb, dark 464b49
pub k_hbf: Rgba,    // light 4f8a2e, dark 6fb04a

// lifetime_items.rs
pub const MIN_COL: f32 = 64.;
pub const NAMES_W: f32 = 330.;
pub const ROW_H: f32 = 22.;

/// Step columns in a plot `width` wide, scrolled right by `scroll`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cols { pub col: f32, pub scroll: f32, pub width: f32, pub count: usize }
impl Cols {
    /// Columns fill the width, but are never narrower than MIN_COL. The scroll is clamped.
    pub fn new(width: f32, count: usize, scroll: f32) -> Cols;
    pub fn x(&self, step: usize) -> f32;
    /// The steps with any part on screen.
    pub fn visible(&self) -> std::ops::Range<usize>;
    pub fn step_at(&self, x: f32) -> Option<usize>;
    /// The scroll that brings `step` fully into view with the least movement.
    pub fn reveal(&self, step: usize) -> f32;
}

/// The text of a row's name.
pub fn row_name(name: &Name, data: &Data) -> String;
pub fn kind_colour(kind: Kind, t: &Tokens) -> Rgba;
/// The colour square beside a name. Notes are an outline.
pub fn kind_swatch(kind: Kind, t: &Tokens) -> gpui::Div;

impl LifetimeView {
    pub(crate) fn render_items(&self, d: &Arc<Data>, cx: &mut Context<Self>) -> AnyElement;
}
```

`middle` keeps `(max - 1).div_ceil(2)` characters from the start and the rest from the end. A `max` of 0 gives an empty string.

**Layout,** from `10-lifetime-items.png`

- **Title row:** `life.lanes`, then Sort with Arrival and Size (`widgets::segmented`). No Items or Stacked toggle.
- **Column header,** which stays put while rows scroll. Per step: its number, the names of its tools joined by commas or `run.no_calls`, and a 4 px bar of `cache.read / cache.prompt`. ▼ beside the number marks a cache cut and □ a compaction. A click selects the step.
- **Rows:** a `uniform_list`, 22 px each. The name part is 330 px: swatch, name cut with `middle` to what fits, and the size as a `number` that opens the item's sources.
- **Bars:** 10 px high, one canvas per row, one rectangle per span. A recorded span is filled with the kind's colour. A Note is a 1 px `ink_muted` outline. A span that is not recorded is a dashed `fill_hl` outline on `soft_hl`.
- **Selected step:** a 2 px `fill_hl` frame around its column, from the header to the last visible row.
- **Selected item:** row in `soft_hl`, a 3 px `fill_hl` bar at the left edge, and `ink` lines above and below its bar.
- **Last row** when `Recorded::Nothing`: `life.nr_items`.
- **Legend:** the kinds present, in `Kind` order, with System and Tools sharing one entry, and `life.leg_nr` when any span is not recorded.
- **Tooltip on a row:** the full name, size, arrival step, and the parts `chars` leaves out.
- **Scrolling:** sideways or Shift+scroll moves the columns, and plain scroll moves the rows. The header and the rows share one offset. J, K and selecting an item reveal the step. Changing the order reveals the selected row.
- Paint only `Cols::visible()`. The canvases must not clone `Data`: pass the `Arc`.

**Strings** (under `life:`)

| Key | Text |
|---|---|
| `k_note` | Note |
| `k_output_unknown` | Output of an earlier step |
| `tt_parts` | %{count} images or other parts are not counted |
| `tt_thinking` | %{count} thinking blocks have no text and are not counted |

- [ ] **Step 1: Write the failing tests**

| Test | Asserts |
|---|---|
| `middle_keeps_both_ends` | `middle("abcdefghij", 5) == "ab…ij"`, `middle("abc", 3) == "abc"`, `middle("ééééé", 4) == "éé…é"`, `middle("abc", 0) == ""` |
| `long_tool_names_stay_apart` | `mcp__repo_index__callers src/a.rs` and the same with `src/b.rs` differ at 28 characters |
| `few_steps_fill_the_width` | `Cols::new(800., 8, 0.)` has `col == 100.` and `visible() == 0..8` |
| `many_steps_scroll` | `Cols::new(640., 40, 1e9)` has `col == 64.`, `scroll == 1920.`, `visible() == 30..40` |
| `reveal_moves_as_little_as_possible` | From `Cols::new(640., 40, 0.)`: `reveal(3) == 0.`, `reveal(12) == 192.` |
| `no_steps_do_not_divide_by_zero` | `Cols::new(800., 0, 0.)` has `visible() == 0..0` and `step_at(10.) == None` |
| `every_name_has_text` | Every row of `l-parent`, `s-background` and `s-solo` has a `row_name` that is not blank |

- [ ] **Step 2: Run** `cargo test -p micromanage-app lifetime`. It fails to compile.
- [ ] **Step 3: Implement.** Run the workspace tests. All pass.
- [ ] **Step 4: Commit** as `Draw context items across an agent's steps (T-52)`.

---

### Task 5: The step card, Prompt and Output (app)

**Files:**
- Create: `crates/micromanage-app/src/lifetime_step.rs`
- Modify: `lifetime_view.rs`, `shell.rs`, `pane.rs`, `docs/design/strings.yml`

**Interfaces:**
- Consumes: `kind_swatch`, `row_name`, `DetailPane`, `SpanView`, `run_view::{call_title, call_facts, call_lines}`
- Produces:

```rust
// pane.rs
/// Lifetime: the step card beside the items.
pub const LIFETIME_STEP: Split;  // key "lifetime.step", Last, default 340, min 260, min_other 560
/// Lifetime: the prompt, output or a line, in the step card's place.
pub const LIFETIME_PANE: Split;  // key "lifetime.pane", Last, default 520, min 320, min_other 460

// lifetime_view.rs
pub(crate) enum Side { Card, Prompt, Detail }
impl LifetimeView {
    pub fn open_item(&mut self, cx: &mut Context<Self>);     // O
    pub fn open_prompt(&mut self, cx: &mut Context<Self>);
    pub fn open_output(&mut self, cx: &mut Context<Self>);
}

// lifetime_step.rs, pure
/// What the cached count says about position.
pub enum ReachText { Nothing, UpTo { step: usize, row: usize }, NotKnown }
pub fn reach_text(c: &CacheReach) -> ReachText;
```

`Through` with `item: None` is `NotKnown`: the count matches, but the item is not recorded.

**Step card,** top to bottom

1. Title: `life.step_title`, and the time from the run's start to `step.start`.
2. Notices for this step, in this order:
   - compacted: `compact_title` with the step before, or `ev_compact` at step 1
   - items left without a compaction: `left_title`
   - both use `left_body` when `left` is `Some`
   - cache cut: `cut_title`, `cut_body`, and `cut_shape` when `shape_changed`
   - not recorded, only when `Recorded::Some`: `nr_step_title` and the reason
3. New, with the count: swatch, name, size. A click selects the item. With `new == None`, a `life.nr` tag and no count.
4. Calls: swatch, tool and target. A click opens the call in the detail pane. None shows `run.no_calls`.
5. Tokens: Prompt, Cached, Cache write, Output. Each is a `number` with the step's usage sources and `MARK_TOKENS`. Under Cached, the reach. These show for older runs too.
6. Prompt and Output buttons. Prompt is disabled when the step's context is not recorded.

**Panes** take the card's place and use `LIFETIME_PANE`:

- **Prompt:** the item count and total characters, then a `uniform_list` of cards in `context.items` order: swatch, name, a `life.tag_new` tag for new ones, size, up to 2 lines of preview, and `life.prompt_more` with the characters after the preview. A click opens the item's first source line in the detail pane.
- **Output:** a `SpanView` titled `life.k_output`. The first section holds the step's text and its response lines. Then comes one section per call, from `call_facts` and `call_lines`.
- **An item (O):** the item's first source line in the detail pane.
- Changing the step closes the item and call panes, while Prompt and Output follow to the new step. If the new step has no recorded prompt, Prompt closes.
- Esc or Close returns to the card.

`OpenRun` is already bound to `o`. Route it to `open_item` when a Lifetime page is on top.

**Strings** (under `life:`)

| Key | Text |
|---|---|
| `cut_body` | The cache reached %{read} of %{prompt} prompt tokens. Step %{prev} read %{prevread}. |
| `cut_shape` | The system prompt or tool definitions changed at this step. |
| `left_title` | Items left the context at step %{step} |
| `left_body` | %{count} items and %{chars} chars left the context. |
| `reach_none` | Nothing was read from the cache |
| `reach_item` | Reached the end of step %{step}'s cache, at %{item} |
| `reach_unknown` | Position not known |
| `nr_step_title` | This step's prompt was not recorded |
| `nr_no_reference` | The response does not name its request. |
| `nr_no_request` | The request it names is not in this file. |
| `nr_no_message` | A message in its request was not found in this file. |
| `nr_no_shape` | Its system prompt and tool definitions were not found in this file. |
| `nr_format` | Line %{line} has a format that is not known: %{reason} |

Remove `cut_tools`, `compact_body`, `cache_row` and `cache_cut_row`: nothing uses them.

- [ ] **Step 1: Write the failing tests**

| Test | Asserts |
|---|---|
| `reach_follows_the_recorded_marker` | `l-cache`: step 1 is `UpTo { step: 0, .. }`, step 3 is `Nothing`, step 4 is `NotKnown` |
| `older_runs_have_no_position` | `s-solo` step 1 is `NotKnown` |
| `every_reason_has_its_own_text` | The five `NotRecorded` variants give five different texts, and none is its key |
| `lifetime_splits_have_their_own_keys` | Add both splits to `every_key_is_unique_and_names_its_screen` |

- [ ] **Step 2: Run, implement, run again.** All workspace tests pass.
- [ ] **Step 3: Commit** as `Show a step's items, calls, tokens and prompt (T-52)`.

---

### Task 6: Check in the running app, and document

**Files:**
- Modify: `scripts/gen_fixtures.py`, `docs/design/interactions.md`, `docs/design/widgets.md`, `docs/design/lifetime.md`, `docs/superpowers/specs/2026-12-23-lifetime-design.md`

- [ ] **Step 1: Add `--long N DIR` to `gen_fixtures.py`.** It writes one recorded session with N steps of one Read each, plus a compaction halfway, into `DIR/projects`, and leaves the committed fixtures alone. Running the script without it produces no diff under `tests/fixtures`.
- [ ] **Step 2: Check each state in the app.** Set `CLAUDE_CONFIG_DIR` to a fixture folder and `LOCALAPPDATA` to a throwaway one. Capture the window with `target/ui-check/shot.ps1` and drive it with `click.ps1`. Never copy the screen or use SendKeys, because the developer's windows may be on top.

| State | Where |
|---|---|
| Normal, an item selected, sorted by size | `l-short`, light and dark |
| Subagent: breadcrumb, spawn step, inspector button, Show in timeline from both pages | `l-parent` |
| Cache cut, position not known | `l-cache` steps 4 and 5 |
| Items left, compacted | `l-leave` steps 4 and 6 |
| Not recorded for some steps | `l-gaps` |
| Not recorded at all, with token counts | `s-solo` |
| Not finished | `s-unfinished` |
| Prompt, Output, an item, a call. Esc closes each, then clears, then goes back. | `l-short` |
| 1280×800: nothing overlaps | `l-parent` |

- [ ] **Step 3: Check a long agent** with `--long 400`, in a release build. Hold J across the steps and scroll both ways. Report the time from click to first content, and any visible stutter.
- [ ] **Step 4: Measure startup** before Task 1 and now, on the same folder. It must not change, because nothing here runs at startup.
- [ ] **Step 5: Update the documents.**
  - `interactions.md`: the navigation diagram (an agent's name opens Lifetime, and Lifetime opens the inspector and the timeline), the J, K, O and Backspace rows, and Show in timeline
  - `widgets.md`: the Lifetime row and the two separators
  - `lifetime.md`: that columns scroll sideways below 64 px, and how notes are named
  - the Lifetime spec, "Differences from the design files": decisions 2 to 5 of this plan
- [ ] **Step 6: Run the full set** from Global Constraints and `bash scripts/check-deps.sh`. Commit as `Document the Lifetime page and check its states (T-52)`.
