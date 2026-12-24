# Tool outputs view, implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Without those skills, do the tasks in order, one at a time, and stop at the end of each for review. Read `CLAUDE.md` first: its hard rules apply here.

**Goal:** A third tab on the Agents page, Tool outputs, shows for one agent group each tool's outputs, their sizes and the share of new values referenced later, by week and by JSON field, and opens any output in its run's Lifetime.

**Architecture:** Core changes the value rule so that JSON keys that are data are merged into `*` and count as values, stores those summaries with the key kinds, also summarises tool results whose context was not recorded, and adds `tool_rollup.rs`, which turns stored summaries into every row and number the view prints. The app reads the summaries on a background thread, calls the rollup, and only places the result. The view is its own entity in `tool_outputs.rs`, shown by `AgentsView` when its third tab is on.

**Tech Stack:** Rust 2024, rusqlite, GPUI, gpui-component, rust-i18n

**Spec:** `docs/superpowers/specs/2026-12-23-lifetime-design.md`, sections "Visible reference" and "Across runs". Design: `docs/design/tool-outputs.md`, images in `docs/design/tool-outputs/`, texts under `tools:` in `docs/design/strings.yml`, brief `docs/design/tool-outputs-brief.md`. Decisions D-33 (one group at a time) and D-34 (keys that are data count as values).

**Covers:** T-60.

## Decisions made here

The design and spec leave these open:

1. **A key is data** when it is made only of ASCII digits, or when it passes the text rule (`is_value`). Both kinds are written `*` in a field path. A data key is also a value when it passes `is_json_value`, at the field of its own merged path: the key `src/a.ts` in `{"files":{"src/a.ts":{…}}}` is a value at `files.*`. Keys made only of digits under 4 characters are merged but are not values.
2. **The kinds of merged keys are kept per field,** as bit flags: 1 for digit keys ("keys are numbers"), 2 for other data keys ("keys are paths"). A field can have both, and then shows both tags.
3. **Tool results with no rebuilt context get a summary,** so older runs are not missing from the view. For each `ToolResult` of the agent's transcript that is not a `ToolResult` item of its Lifetime: the tool is its call's name, the step is the step after its call (or the call's step when that is the last), the size is `ToolResult.chars`, no values, outcome Not known, no fields. A result whose call is in no step is left out, and a test pins that.
4. **The output tables are rebuilt when their columns change.** `output_fields` gains `keys`. If an existing database lacks it, the three output tables are dropped and created again. `RULE_VERSION` becomes 2, so every file is summarised again anyway.
5. **A tool's share** is the sum of its referenced values over the sum of its new values. It is Not known when every output is Not known, Nothing new when there are no new values, and a number otherwise.
6. **The median size** is `history::percentile(sorted, 50.0)`, rounded to a whole character, as the Agents page does for runs.
7. **Weeks** start on Monday, UTC (`history::week_start`). Every week from the first output's to the last output's is listed, and a week with no outputs has a count of 0 and no share, which breaks the line.
8. **Lists:** tools by number of outputs, largest first, then by name. Fields by new values, largest first, then by path. A text tool's outputs newest first. All tools lists the largest outputs, largest first. Every list shows every row: the tables are virtual.
9. **"The share comes from…"** shows when a tool has fewer than 5 outputs.
10. **Progress** counts the parsed transcripts of the projects in the picker. The view polls it every 2 seconds while it is incomplete and the tab is on, and stops once it is complete.
11. **Open in Lifetime** opens the output's run at the step where it arrived, with its item selected. `Page::Lifetime` gains `item: Option<String>`, a `tool_use_id`.
12. **At less than 640 px for the tool table,** the Median and By week columns are hidden.
13. **Runs: All | Selected** shows only while runs are selected on the heatmap. Selected narrows every number to those runs.

## Global Constraints

- No AI calls, no network access. The same input gives the same output.
- The app computes no metric. Counts, sums, shares, medians, orders and weeks come from core. Turning a value into pixels or a string is fine.
- `micromanage-core` depends on no UI crate. `bash scripts/check-deps.sh` passes.
- Every number on the view opens its transcript lines with `widgets::number`. An output's line is its stored `path` and `line`.
- Never write "unused", "wasted", "ignored" or "bloated" in code, comments or UI text. The words are "no visible reference".
- No ranking of tools by how bad they are, no scores, no red and green for good and bad.
- The four outcomes are never merged: Referenced, No visible reference, Nothing new to trace, Not known.
- Sizes are characters. No output shows a token count.
- Hints (the share, referenced counts, outcomes) use the `hint` style with a ◇, exact facts do not, as on the Lifetime page.
- UI text comes from `docs/design/strings.yml`, under `tools:`. Colours and text sizes go only in `theme.rs`.
- Steps are 0-based in code and 1-based on screen.
- Tests use committed fixtures and never read the real `~/.claude`.
- Before each commit: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.

## Review Focus

1. **The pass is still running when the tab opens.** The status line shows "N of M transcripts summarised", the partial notice names how many of the group's runs are covered, numbers grow as the pass goes on, and polling stops once it is done. Tasks 3 and 5.
2. **A database from the previous version.** Opening it rebuilds the output tables, the progress reads 0 of M, and nothing crashes on the missing column. Task 2.
3. **A group whose runs are all older.** Every output is Not known with its real size, the share says Not known, and the view never says "No tool outputs" for them. Tasks 2, 3 and 6.
4. **One session id in two projects.** Outputs are matched to runs by transcript file, never by session id alone, so the project picker never mixes them. Tasks 2 and 3.
5. **A field path with keys that are data, in an opened Lifetime item.** The key and the values under it are marked in the JSON, and the field counts there agree with the view. Task 1.

## Files

| File | Change |
|---|---|
| `crates/micromanage-core/src/references.rs` | Data keys: merged into `*`, counted as values, kinds per field. `RULE_VERSION = 2`. |
| `crates/micromanage-core/src/item_text.rs` | Marks in an opened JSON item follow merged paths and mark keys. |
| `crates/micromanage-core/src/handoff.rs` | Placed key values at their merged field. |
| `crates/micromanage-core/src/tool_output.rs` | `FieldCount.keys`; summaries for results with no rebuilt context. |
| `crates/micromanage-core/src/index/schema.rs`, `index/outputs.rs` | `keys` column, table rebuild, `output_status`. |
| `crates/micromanage-core/src/history.rs` | `RunRow.file`, `RunRow.claude_code`. |
| `crates/micromanage-core/src/tool_rollup.rs` (new) | Everything the view prints. |
| `crates/micromanage-app/src/nav.rs`, `lifetime_view.rs`, callers | `Page::Lifetime.item`. |
| `crates/micromanage-app/src/agents.rs` | Third tab; hands the scope to the view. |
| `crates/micromanage-app/src/tool_outputs.rs` (new) | The view: loading, status line, tables, detail pane. |
| `crates/micromanage-app/src/tool_charts.rs` (new) | Share bars, outcome bars, sparklines, the weekly chart. |
| `crates/micromanage-app/src/pane.rs` | `TOOLS_DETAIL` split. |

---

### Task 1: Keys that are data (core rule)

**Files:**
- Modify: `crates/micromanage-core/src/references.rs`
- Modify: `crates/micromanage-core/src/item_text.rs:195-260` (`json_lines`)
- Modify: `crates/micromanage-core/src/handoff.rs:470-490`
- Test: the `tests` modules of those files

**Interfaces:**
- Produces: `pub struct KeyKinds(pub u8)` in `references.rs`, with `pub const NUMBERS: u8 = 1`, `pub const PATHS: u8 = 2`, `fn has(self, bit: u8) -> bool`, `Default` (empty), `BitOrAssign`.
- Produces: `Part` gains `pub keys: KeyKinds`, empty for lines.
- Produces: `pub(crate) fn is_data_key(key: &str) -> bool`.
- Produces: `RULE_VERSION = 2`.

- [ ] **Step 1: Write the failing tests** in `references.rs`

```rust
#[test]
fn keys_that_are_data() {
    for k in ["100", "7", "src/a.ts", "run_77", "v2.1"] {
        assert!(is_data_key(k), "{k}");
    }
    for k in ["files", "lines", "Notice period", "b.c", "x-forwarded-for", ""] {
        assert!(!is_data_key(k), "{k}");
    }
}

#[test]
fn data_keys_are_merged_and_counted() {
    let v = json(r#"{"files":{"src/a.ts":{"pct":71.4},"src/b.ts":{"pct":12.5}},"rows":{"100":["x_11"],"7":["y_22"]}}"#).unwrap();
    let got = json_values(&v);
    let want = [
        ("files.*", "src/a.ts"), ("files.*", "src/b.ts"),
        ("files.*.pct", "71.4"), ("files.*.pct", "12.5"),
        ("rows.*[]", "x_11"), ("rows.*[]", "y_22"),
    ];
    assert_eq!(got, want.map(|(f, v)| (f.to_string(), v.to_string())));
}
```

The order inside one field follows the sorted keys, as `walk` does today, and the sort by field is stable. "7" and "100" are merged but are not values, because they are under 4 characters.

Add to the l-refs tests in `tool_output.rs` or `references.rs` (whichever already loads `l-refs`): the `mcp__ci__report` result has a part at `Place::Field("by_file.*")` whose `keys.has(KeyKinds::PATHS)` and whose one value is `src/only.rs`, with no match.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p micromanage-core references`
Expected: FAIL, `is_data_key` not found.

- [ ] **Step 3: Implement**

- `is_data_key(k)`: non-empty and all ASCII digits, or `is_value(k)`.
- `walk` writes `*` in place of a data key, and passes the kinds of the keys merged along the current path to its callback. `json_values` emits each data key that passes `is_json_value` as a value at its merged path (`files.*`), before descending into it.
- `Reading` keeps the kinds per field (`HashMap<String, KeyKinds>`) and `trace` sets `Part.keys` when it creates a `Place::Field` part.
- `strings` and `keys` stay as they are: keys still go into the item's texts, so a later item with the same key is not the first.
- `placed_texts` (handoff) places a data key that is a value at its merged field instead of `None`, so `Where::Field` names `files.*`.
- `json_lines` in `item_text.rs` builds the same merged path while it reads the pretty JSON: a data key becomes `*`. On a key line, if `fields` has the key text under `<parent>.*`, mark the key's characters inside the quotes.
- `RULE_VERSION = 2`, with a comment naming D-34.

- [ ] **Step 4: Add the opened-item test** in `item_text.rs`, using its `with_result` helper with `{"by_file":{"src/only.rs":3,"src/two.rs":4}}` and a later step that writes `src/two.rs` (follow how the helper's existing tests add a later write; if none does, use the existing `field` trace helper): the line holding `"src/two.rs":` has one mark over `src/two.rs`, and the line holding `"src/only.rs":` has none.

- [ ] **Step 5: Run all core tests and update the counts that changed**

Run: `cargo test -p micromanage-core`
Expected: PASS after updating assertions that counted the `mcp__ci__report` result's values or fields in `l-refs`, which now include `src/only.rs` at `by_file.*`. Change only counts that this rule explains, and say which in the commit message.

- [ ] **Step 6: Commit**

```bash
git add crates/micromanage-core
git commit -m "Count JSON keys that are data as values, merged into *"
```

### Task 2: Summaries with key kinds and for results with no context (core)

**Files:**
- Modify: `crates/micromanage-core/src/tool_output.rs`
- Modify: `crates/micromanage-core/src/index/schema.rs`, `crates/micromanage-core/src/index/outputs.rs`
- Modify: `crates/micromanage-core/src/history.rs` (and the `RunRow` literals in `history.rs`, `deltas.rs`, `crates/micromanage-app/src/agents.rs` tests)

**Interfaces:**
- Consumes: `KeyKinds`, `Part.keys` from Task 1.
- Produces: `FieldCount` gains `pub keys: KeyKinds`.
- Produces: `pub fn summaries(life: &Lifetime, transcript: &Transcript) -> Vec<OutputSummary>`, in step order, then line. `summarise` passes the agent's transcript.
- Produces: `pub struct OutputStatus { pub path: String, pub project: String, pub current: bool, pub error: Option<String> }` and `Index::output_status(&self) -> Result<Vec<OutputStatus>>`, one per parsed file, by path. `current` means summarised with this rule from this size and modification time.
- Produces: `RunRow` gains `pub file: String` (the agent's transcript file, `transcript.file`) and `pub claude_code: Option<String>` (the last of `transcript.versions`).

- [ ] **Step 1: Write the failing tests** in `tool_output.rs`

```rust
#[test]
fn every_tool_result_has_one_summary() {
    for (id, agents) in [("l-handoff", 2), ("s-solo", 1)] {
        let s = session(id); // s-solo comes from the main fixtures; load it the way lifetime.rs's tests do
        for a in 0..agents {
            let got = summarise(&s, a).unwrap();
            let results: Vec<_> = s.agents[a].transcript.tool_results().collect();
            assert_eq!(got.len(), results.len(), "{id} agent {a}");
            for r in &results {
                assert_eq!(got.iter().filter(|o| o.tool_use_id == r.tool_use_id).count(), 1);
            }
        }
    }
}

#[test]
fn results_without_context_are_not_known() {
    let s = session("s-solo");
    let got = summarise(&s, 0).unwrap();
    assert!(!got.is_empty());
    for o in &got {
        assert_eq!(o.outcome, OutputOutcome::NotKnown);
        assert_eq!((o.new_values, o.referenced), (0, 0));
        assert!(o.fields.is_empty());
        let r = s.agents[0].transcript.tool_results().find(|r| r.tool_use_id == o.tool_use_id).unwrap();
        assert_eq!((o.chars, o.line), (r.chars, r.at.line));
    }
}
```

Use the real agent counts of `l-handoff` from its existing test. If `s-solo` has no tool result, pick the older fixture that has one and say so in the test's comment. Also add `a_result_without_its_call_is_left_out`, built from a `Lifetime` and `Transcript` in memory if that is practical, otherwise by copying a fixture and removing the call's line.

In `index/outputs.rs`:

```rust
#[test]
fn field_kinds_are_stored() // l-refs: the stored `by_file.*` field reads back with KeyKinds::PATHS.

#[test]
fn an_old_output_table_is_rebuilt() // create output_fields without `keys` in a fresh database, open it with Index, then output_progress() is 0 done and tool_outputs() is empty, without an error.

#[test]
fn status_names_each_file() // after a pass over the fixtures: one OutputStatus per parsed file, all current, the unreadable one from a_file_that_cannot_be_read_is_stored_with_its_error has its error, and changing a file's size makes it not current.
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p micromanage-core tool_output index::outputs`
Expected: FAIL.

- [ ] **Step 3: Implement**

- `summaries` adds the results that are not items, per Decision 3, merged into step order.
- `output_fields` gets `keys INTEGER NOT NULL DEFAULT 0`. In `migrate`, before `OUTPUTS` runs, if `output_fields` exists without `keys` (`PRAGMA table_info`), drop `output_fields`, `tool_outputs` and `output_files`. Write and read `keys` in `write_outputs` and `tool_outputs`.
- `output_status` joins `files` (parsed only) with `output_files` the way `output_progress` does. `output_progress` stays as it is.
- `history::rows` fills `file` and `claude_code`.

- [ ] **Step 4: Run all tests**

Run: `cargo test --workspace`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates
git commit -m "Store key kinds and summarise tool results without a rebuilt context"
```

### Task 3: The rollup (core)

**Files:**
- Create: `crates/micromanage-core/src/tool_rollup.rs`, registered in `lib.rs`
- Test: its `tests` module

**Interfaces:**
- Consumes: `StoredOutput`, `OutputStatus`, `KeyKinds`, `OutputOutcome`, `history::{week_start, percentile, RunRow}`.
- Produces:

```rust
pub struct Rollup { pub all: ToolRow, pub tools: Vec<ToolRow> }
pub struct ToolRow {
    pub tool: Option<String>,          // None for All tools
    pub outputs: Vec<usize>,           // indices into the slice given to `rollup`, in list order (Decision 8)
    pub chars: u64, pub median_chars: u64, pub largest_chars: u64,
    pub new_values: u64, pub referenced: u64,
    pub outcomes: Outcomes,
    pub json_outputs: usize,           // outputs with at least one field
    pub weeks: Vec<Week>,
    pub fields: Vec<FieldRow>,
}
pub struct Outcomes { pub referenced: usize, pub no_reference: usize, pub nothing_new: usize, pub not_known: usize }
pub struct Week { pub start: Ts, pub outputs: usize, pub new_values: u64, pub referenced: u64 }
pub struct FieldRow { pub field: String, pub keys: KeyKinds, pub outputs: usize, pub new_values: u64, pub referenced: u64 }
pub enum Share { Known(f64), NothingNew, NotKnown }
impl ToolRow { pub fn share(&self) -> Share; pub fn sources(&self, all: &[StoredOutput]) -> Vec<Source> }
impl Week { pub fn share(&self) -> Option<f64> }          // None when no new values
impl FieldRow { pub fn share(&self) -> Option<f64> }
pub fn rollup(outputs: &[StoredOutput], include: impl Fn(&StoredOutput) -> bool) -> Rollup;

pub struct Progress { pub done: usize, pub total: usize, pub failed: Vec<(String, String)> } // (path, error), by path
pub fn progress(status: &[OutputStatus], project: Option<&str>) -> Progress;
/// Runs in scope whose transcript is summarised, of all runs in scope.
pub fn covered(status: &[OutputStatus], runs: &[&RunRow]) -> (usize, usize);
```

`sources` gives one `Source { at: LineRef { file: path, line }, role: Counted }` per output of the row.

- [ ] **Step 1: Write the failing tests,** on `StoredOutput`s built in the test (a small helper `out(tool, path, ts, chars, new, referenced, outcome, fields)`):

```rust
#[test] fn share_is_pooled()            // outputs (new 100, ref 1) and (new 10, ref 9): share Known(10/110), not the mean of 0.01 and 0.9.
#[test] fn share_states()               // all NotKnown -> Share::NotKnown; only NothingNew -> Share::NothingNew.
#[test] fn outcomes_stay_apart()        // one of each outcome: each count is 1, all.outputs.len() == 4.
#[test] fn tools_by_outputs_then_name() // Read x3, Grep x3, Bash x1 -> ["Grep", "Read", "Bash"]; all.tool == None.
#[test] fn median_and_largest()         // chars 10, 20, 30, 1000 -> median_chars == percentile(&[10,20,30,1000], 50.0).round(), largest 1000.
#[test] fn weeks_keep_gaps()            // outputs in the weeks of 2026-11-02 and 2026-11-16 -> three weeks, the middle one with outputs 0 and share None.
#[test] fn fields_add_up_across_outputs() // two outputs with `files.*` (new 3, ref 1) and (new 2, ref 0) -> one row: outputs 2, new 5, referenced 1, keys PATHS; rows sorted by new values, then path.
#[test] fn include_narrows_everything() // include only path "a": every count follows.
#[test] fn text_tool_outputs_newest_first_and_all_tools_largest_first()
#[test] fn progress_follows_the_project() // statuses in projects p and q; progress(Some("p")) counts only p; failed lists (path, error) by path.
#[test] fn covered_counts_runs_by_file()  // two runs in one session id but different files; only one current -> (1, 2).
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p micromanage-core tool_rollup`
Expected: FAIL, module not found.

- [ ] **Step 3: Implement** the module with the signatures above. Sort with total orders only (no float comparisons for ordering), so the same input gives the same output.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p micromanage-core tool_rollup`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/micromanage-core
git commit -m "Add the tool output rollup for the Agents page"
```

### Task 4: Open a Lifetime at an item (app)

**Files:**
- Modify: `crates/micromanage-app/src/nav.rs:90-96`, `crates/micromanage-app/src/lifetime_view.rs:259-310`, every `Page::Lifetime {` site (six) and the shell where it builds `LifetimeView`

**Interfaces:**
- Produces: `Page::Lifetime { session_id, title, agent, step, flag, item: Option<String> }`. `item` is a `tool_use_id`. When it names a tool result item of the agent, the page opens with that row selected and its arrival step selected. Otherwise it behaves as today.

- [ ] **Step 1: Write the failing test** for the pure part. Move the choice into a function in `lifetime_view.rs` and test it:

```rust
/// The row of the tool result for `tool_use_id`, if the page has one.
fn row_of_call(page: &LifetimePage, tool_use_id: &str) -> Option<usize>;

#[test]
fn an_item_is_found_by_its_call() // load l-handoff's page as other lifetime_view tests do; the Grep result's tool_use_id gives its row, an unknown id gives None.
```

If `lifetime_view.rs` has no test that loads a page, put the function and the test in `micromanage-core/src/lifetime_page.rs` as `LifetimePage::row_of_call(&self, tool_use_id: &str) -> Option<usize>`.

- [ ] **Step 2: Run it to see it fail**

Run: `cargo test -p micromanage-app lifetime` (or `-p micromanage-core lifetime_page`)
Expected: FAIL.

- [ ] **Step 3: Implement.** Add the field with `item: None` at every existing site. In `LifetimeView::new`, after the data is in and before `restored`, an `item` that is found sets the step to that row's `first` and the item to the row. A flag still wins over an item.

- [ ] **Step 4: Run all tests**

Run: `cargo test --workspace`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/micromanage-app crates/micromanage-core
git commit -m "Open a Lifetime page with a tool result selected"
```

### Task 5: The tab, loading and the status line (app)

**Files:**
- Create: `crates/micromanage-app/src/tool_outputs.rs`
- Modify: `crates/micromanage-app/src/agents.rs` (the `Chart` enum, `render_chart`'s tab row, `render`), `crates/micromanage-app/src/main.rs` (module), `crates/micromanage-app/src/store.rs` only if a getter is needed

**Interfaces:**
- Consumes: `Index::tool_outputs`, `Index::output_status`, `tool_rollup::{rollup, progress, covered}`, `RunRow.file`.
- Produces: `pub struct ToolOutputsView` with `pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self` and `pub fn set_scope(&mut self, scope: ToolScope, cx: &mut Context<Self>)`, where

```rust
pub struct ToolScope {
    pub group: String,                // the agent picker's label, for texts
    pub project: Option<String>,
    pub runs: Vec<RunRow>,            // the rows in view
    pub selected: Option<Vec<RunRow>>,// Some while runs are selected on the heatmap
}
```

- [ ] **Step 1: Write the failing tests** for the pure helpers in `tool_outputs.rs`:

```rust
/// The status line's text: tools.done or tools.progress, plus tools.failed / tools.failed_one.
fn status_text(p: &Progress) -> String;
#[test] fn status_says_done_or_how_far() // (214, 214, []) -> "All 214 transcripts summarised"; (41, 124, two failed) -> "41 of 124 transcripts summarised" and "2 failed".

/// Which files the view counts: those of the runs in scope, or of the selected ones.
fn files_in(scope: &ToolScope, use_selected: bool) -> HashSet<String>;
#[test] fn selection_narrows_files()
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p micromanage-app tool_outputs`
Expected: FAIL.

- [ ] **Step 3: Implement.**
- `Chart::Tools` is the third tab, `tools.tab`. When it is on, `AgentsView::render` shows the header and one full-width panel with the tab row and the `ToolOutputsView`, in place of the charts, the selection panel and the runs table (`tool-outputs.md`, Layout). `AgentsView` calls `set_scope` whenever `refilter` or `selection_changed` runs.
- Loading: on `set_scope`, and every 2 seconds while `progress.done < progress.total` and the tab is on, a background task locks the index, reads `tool_outputs()` and `output_status()`, unlocks, and runs `rollup`, `progress` and `covered` for the scope. Keep the last result on screen until the new one is in. Re-running the rollup for a new scope does not re-read the index.
- The status line: Runs All | Selected (only with a selection), the progress bar or "All N transcripts summarised", the failed count, and "Blue ◇ is a hint" (`life.hint_legend` or the key the Lifetime page uses). While incomplete, `tools.partial` under it. Failed files open a list under `tools.failed_h`, each named by its run's title and agent, with its error.
- States: no outputs and no runs with tool calls in scope: `tools.empty_title` and `tools.empty_body` (agent, run count). Every output Not known: `tools.old_title` and `tools.old_body` with the newest `claude_code` of the runs in scope, above the table.

- [ ] **Step 4: Run the tests and the smoke check**

Run: `cargo test -p micromanage-app tool_outputs` then `cargo run -p micromanage-app -- --smoke`
Expected: PASS, and the smoke run exits 0.

- [ ] **Step 5: Commit**

```bash
git add crates/micromanage-app
git commit -m "Add the Tool outputs tab to the Agents page, with its progress"
```

### Task 6: The tool table (app)

**Files:**
- Modify: `crates/micromanage-app/src/tool_outputs.rs`
- Create: `crates/micromanage-app/src/tool_charts.rs`
- Modify: `crates/micromanage-app/src/pane.rs` (`TOOLS_DETAIL`: horizontal, the detail pane sized, default 560, min 380, other min 420, gapped)

**Interfaces:**
- Consumes: `Rollup`, `ToolRow::share`, `Outcomes`, `Week::share`.
- Produces: in `tool_charts.rs`, `pub fn share_bar(share: Share, t: &Tokens) -> impl IntoElement`, `pub fn outcome_bar(o: &Outcomes, t: &Tokens) -> impl IntoElement`, `pub fn sparkline(weeks: &[Week], marks: &[(Ts, String)], t: &Tokens) -> impl IntoElement`. Outcome colours: Referenced filled `hint`, No visible reference outlined `hint`, Nothing new grey (`fill_hl` or the Lifetime page's grey), Not known dashed amber, as in `tool-outputs.md`, Outcomes.

- [ ] **Step 1: Write the failing tests** for the pure helpers:

```rust
/// The Referenced cell: a percentage with one decimal under 10 % ("9.4%", "18%"), "Nothing new" or "Not known".
fn share_text(s: Share) -> String;
#[test] fn share_cells() // Known(0.094) -> "9.4%", Known(0.18) -> "18%", NothingNew -> "Nothing new", NotKnown -> "Not known".

/// Columns shown for a table this wide.
fn columns(width: f32) -> Vec<Col>;
#[test] fn narrow_tables_hide_median_and_weeks() // 639 -> no Median, no By week; 640 -> all seven.
```

Use the rounding the screens show (`18%`, `9.4%`, `3.5%`); if `format.rs` already has a percent helper, use it and test that instead.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p micromanage-app tool_outputs`
Expected: FAIL.

- [ ] **Step 3: Implement** the tool table as a `DataTable` with a `TableDelegate`, like `AgentRows`: All tools first and pinned, then the tools. Columns Tool (shortened in the middle, as Lifetime does), Outputs, Size, Median, Referenced (bar and text), Outcomes, By week, sortable by header, starting by Outputs. The legend and `tools.rule` under the table. Every count opens its outputs' lines through `widgets::number` with `ToolRow::sources`. J and K move the row, Enter opens the tool in the detail pane, Esc goes back to All tools: route them from `shell.rs` through `AgentsView` when the tab is on.

- [ ] **Step 4: Run the tests and look at it** in the running app on the fixtures (see Task 8 for how), against `03c-tool-outputs.png`.

- [ ] **Step 5: Commit**

```bash
git add crates/micromanage-app
git commit -m "Add the tool table to the Tool outputs view"
```

### Task 7: The detail pane (app)

**Files:**
- Modify: `crates/micromanage-app/src/tool_outputs.rs`, `crates/micromanage-app/src/tool_charts.rs`

**Interfaces:**
- Consumes: the selected `ToolRow`, `FieldRow`, `Week`, `StoredOutput`, `history::version_marks` for the rows in scope, `Page::Lifetime.item` from Task 4.
- Produces: `pub fn week_chart(weeks: &[Week], marks: &[(Ts, String)], t: &Tokens) -> impl IntoElement` in `tool_charts.rs`.

- [ ] **Step 1: Write the failing tests** for the pure helpers:

```rust
/// Rows of the Fields tab for the filter: All, Referenced (referenced > 0), No visible reference (referenced == 0).
fn fields_for(rows: &[FieldRow], filter: FieldFilter) -> Vec<&FieldRow>;
#[test] fn field_filters()

/// The tags a field shows: tools.merged_digits, tools.merged_paths, both or none.
fn key_tags(k: KeyKinds) -> Vec<String>;
#[test] fn key_tags_follow_the_kinds()

/// The page an output opens.
fn lifetime_page(o: &StoredOutput, runs: &[RunRow], title: &str) -> Option<Page>;
#[test] fn an_output_opens_its_run_at_its_step() // matched by RunRow.file == o.path; step Some(o.summary.step), item Some(tool_use_id); no run -> None.
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p micromanage-app tool_outputs`
Expected: FAIL.

- [ ] **Step 3: Implement,** following `tool-outputs.md`, Detail pane:
- Header: the tool name with `tools.kind_json` when `json_outputs > 0`, else `tools.kind_text`; outputs, total and median size; `tools.d_share` (or `tools.d_share_unknown`).
- The outcome bar with a count per outcome.
- `tools.week_h`: the weekly chart, a dashed line and short hash at each definition change, and each week's output count under the axis (`tools.week_outputs`). With `Share::NotKnown`, output counts only and `tools.week_unknown`.
- The list: for All tools, `tools.largest`. For a text tool, its outputs, and `tools.no_fields` instead of a Fields tab. For a JSON tool, the tabs `tools.d_tab_fields` and `tools.d_tab_outputs`, the filters `tools.f_all`, `tools.f_ref_n`, `tools.f_none_n`, `tools.f_from`, and the fields table (Field with its tags, In outputs, New values, Referenced, Share). `[` and `]` switch the tabs.
- Output rows: run title, `tools.o_sub` or `tools.o_sub_tool`, size, `tools.of`, and the outcome (`tools.oc_ref_last` with the step 1-based, or one of the others). Enter or `tools.open_lifetime` goes to `lifetime_page(…)`.
- `tools.small_note` when the tool has fewer than 5 outputs.
- The detail pane sits behind `TOOLS_DETAIL`, so the separator can be dragged and a double-click resets it.

- [ ] **Step 4: Run the tests and look at it** against `03d-text-tool.png`, `03e-json-tool.png` and `03g-two-outputs.png`.

- [ ] **Step 5: Commit**

```bash
git add crates/micromanage-app
git commit -m "Add the detail pane to the Tool outputs view"
```

### Task 8: Check in the running app, and document

**Files:**
- Modify: `docs/superpowers/specs/2026-12-23-lifetime-design.md` ("As built (T-60)" under "Across runs"), `docs/design/tool-outputs.md` (differences, if any), `CLAUDE.md` only if a command changed

- [ ] **Step 1: Check every state in the running app** on fixture transcripts (`CLAUDE_CONFIG_DIR` pointing at a copy of the fixtures, never the real `~/.claude`). Use PrintWindow and PostMessage on an off-screen window with `WS_EX_NOACTIVATE`, never screen copies or SendKeys, so the developer's focus is never taken. Compare with each image in `docs/design/tool-outputs/`: the tool list, a text tool, a JSON tool, summarising in progress (start the app on a fresh cache folder and capture before the pass ends), two outputs, all Not known (an older fixture group), no tool outputs, dark, and 1280×800.

- [ ] **Step 2: Measure** startup before and after (median of 5, as earlier plans did), and the time from opening the tab to the first table on a large copied folder (`gen_fixtures.py --long N DIR`). Startup must not get slower.

- [ ] **Step 3: Write "As built (T-60)"** in the spec: the key rule as built, the summaries for results with no context, the table rebuild, the measurements, and any difference from `tool-outputs.md`.

- [ ] **Step 4: Run everything**

Run: `cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && bash scripts/check-deps.sh`
Expected: all pass.

- [ ] **Step 5: Commit**

```bash
git add docs
git commit -m "Record the Tool outputs view as built"
```
