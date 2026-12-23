# Lifetime page: references and the opened item, implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Without those skills, do the tasks in order, one at a time, and stop at the end of each for review. Read `CLAUDE.md` first: its hard rules apply here.

**Goal:** The Lifetime page shows how long each item kept being referenced, at which steps, and which lines or fields of a tool result the agent wrote again later.

**Architecture:** Core turns `Item::trace` (T-54) into what the page draws: the step from which an item is pale, its marks, the pale part of each kind, and an opened item's text with marked ranges. The app adds two colours, draws them in all four forms and in the motion between them, and gets one new file for the opened item.

**Tech Stack:** Rust 2024, GPUI, gpui-component, rust-i18n, Python 3 for one fixture option

**Spec:** `docs/superpowers/specs/2026-12-23-lifetime-design.md`, section "Visible reference". Design: `docs/design/lifetime.md`, images `10`, `10b`, `10c`, `10d`, `12` and `12b` in `docs/design/lifetime/`, and "Lifetime (added)" in `docs/design/tokens.md`.

**Covers:** T-55 only. It builds on T-54, so start from `main` once `lifetime-references` is merged.

## Not in this plan

| Left out | Task |
|---|---|
| "Open code-reviewer #1 at step 6", brief and follow-up links, dashed and solid lines between agents | T-56 |
| Flag bar and stepper, the "Repeated work" tag in the opened handback | T-57 |

Do not draw disabled controls or empty legends for these.

## Decisions made here

1. **"Nothing new to trace" is drawn solid, without ◇.** Pale makes a claim: no visible reference after this point. That cannot be said of an item with nothing to trace. The tooltip and the selected item say "Nothing new to trace". An item whose outcome is `NotKnown` is solid too, and says that a step it may have been in was not recorded. When `Trace::late` is set and there are references, the text adds "at least".
2. **Clicking a tool result still selects it and shows the step card,** as in images 10 and 10b and as it works now. Image 12 shows the opened item, but not how it was opened. O opens it, and so does an Open button in a new "Selected item" part of the step card.
3. **Solid runs to the end of the column of the last reference.** An item with no visible reference is pale from its first step.
4. **The share is K of M values in tooltips, and lines or fields where the item is opened.** The spec asks for the share wherever the last reference is shown.
5. **In Stacked, a part under 6 px high has no ◇** unless it is the selected item. At 40 steps the diamonds would otherwise cover the stacks. The tooltip still gives the last reference.
6. **A JSON result is shown indented, one field per line,** with keys in their own order. Its line numbers belong to that view, not to the transcript.
7. **An entry under "Referenced later" opens the transcript line the agent wrote.** Close returns to the opened item.
8. **Runs with no recorded context keep today's look:** no pale parts, no marks and no hint text.

## Global Constraints

- The app computes no metric. Which values match, K, M, steps and pale sizes all come from core.
- UI text only in `docs/design/strings.yml`. Colours and text sizes only in `theme.rs`.
- Never write "unused", "wasted" or "ignored". The words are "no visible reference". Never add references to Findings.
- `hint` and `soft-hint` are used for hints and nothing else.
- Every number opens its transcript lines with `widgets::number`.
- Tests use synthetic fixtures and never read the real `~/.claude`. `l-refs` is the fixture for references.
- Before each commit: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
- Work on the branch `lifetime-page-references`.

## Review Focus

1. **A result of 10,000 lines, or one line of 1 MB.** The pane opens and scrolls without a pause. Tasks 2 and 5.
2. **An item referenced at every step of a 1,000-step agent.** Marks on the same pixel are painted once. Task 3.
3. **An item with a gap in the middle.** Its unrecorded steps stay dashed, the pale part starts in the right place on both sides of the gap, and a mark inside the gap is still drawn. Task 3.
4. **The transcript changed or was deleted while the page is open.** Opening an item says that it could not be read. Tasks 2 and 5.
5. **A value that is on many lines, and several values on one line.** Every occurrence is marked, and overlapping ranges do not panic. Task 2.

## Files

| File | Responsibility |
|---|---|
| `crates/micromanage-core/src/lifetime_page.rs` | Pale steps, marks and pale sizes by kind |
| `crates/micromanage-core/src/item_text.rs` (new) | An item's text with marked ranges |
| `crates/micromanage-app/src/theme.rs` | `hint`, `soft_hint`, `pale(kind)` |
| `crates/micromanage-app/src/lifetime_marks.rs` (new) | Painting ◇ and ticks, and the reference texts shared by tooltip, box and card |
| `crates/micromanage-app/src/lifetime_items.rs`, `lifetime_stack.rs`, `lifetime_motion.rs` | Solid and pale parts, marks, legend |
| `crates/micromanage-app/src/lifetime_open.rs` (new) | The opened item |
| `crates/micromanage-app/src/lifetime_step.rs`, `lifetime_view.rs` | "Selected item" in the card, O, `Side::Item` |

---

### Task 1: What the page needs from a trace (core)

**Files:**
- Modify: `crates/micromanage-core/src/lifetime_page.rs` and its tests

**Interfaces:**
- Consumes: `Item::trace`, `Trace::{outcome, steps}`, `Outcome`
- Produces:

```rust
pub struct Row {
    // as before, and:
    /// The first step without a later visible reference. `None` when nothing
    /// can be said: nothing new to trace, not known, or no recorded context.
    pub pale_from: Option<usize>,
    /// The steps with a visible reference to it.
    pub marks: Vec<usize>,
}
pub struct StepFacts {
    // as before, and:
    /// The part of `kinds` that is pale at this step.
    pub pale: Option<[u64; 7]>,
}
pub struct KindSize {
    // as before, and:
    /// The items that are pale at the step, with their lines.
    pub pale: Traced<u64>,
}
impl LifetimePage {
    /// `None` when no step is recorded.
    pub fn trace(&self, row: usize) -> Option<&Trace>;
}
```

`pale_from` is `last + 1` for `Referenced { last }`, `first` for `NoReference`, and `None` for `NothingNew` and `NotKnown`. An item is pale at step `s` when `pale_from <= s`.

- [ ] **Step 1: Write the failing tests** on `l-refs` (steps from 0)

| Test | Asserts |
|---|---|
| `rows_know_where_they_turn_pale` | Read result: `pale_from == Some(3)`, `marks == [1, 2]`. Output of step 2: `Some(first)`, no marks. Edit result: `None`, no marks. |
| `pale_sizes_are_part_of_the_kinds` | At every recorded step of every `l-` fixture, each `pale[k] <= kinds[k]`, and `pale[k]` is the sum over the rows of that kind that are pale there |
| `kinds_at_splits_off_the_pale_part` | At step 3, `Kind::Result`'s `pale` counts the Read and the report results and not the Edit result, and its sources are their lines |
| `older_runs_say_nothing` | `s-solo`: every `pale_from` is `None`, `marks` is empty and `trace(0)` is `None` |

- [ ] **Step 2: Run** `cargo test -p micromanage-core lifetime_page`. It fails to compile.
- [ ] **Step 3: Implement,** run again. All pass.
- [ ] **Step 4: Commit** as `Say where each item turns pale (T-55)`.

---

### Task 2: An item's text with its marks (core)

**Files:**
- Create: `crates/micromanage-core/src/item_text.rs` with its tests
- Modify: `crates/micromanage-core/src/lib.rs`, `references.rs` (`runs`, `result_text` and `json` become `pub(crate)`)

**Interfaces:**
- Consumes: `LifetimePage::trace`, `Item::{kind, sources, message, preview, chars}`, `line_detail::pretty_json`, `source::read_lines`
- Produces:

```rust
pub struct ItemText {
    pub lines: Vec<TextLine>,
    /// Shown indented, with parts that are fields.
    pub json: bool,
}
pub struct TextLine {
    pub text: String,
    /// Sorted, without overlaps.
    pub marks: Vec<TextMark>,
}
pub struct TextMark {
    /// Bytes of `text`, on character boundaries.
    pub range: Range<usize>,
    /// An index into `Trace::values`. That value has at least one match.
    pub value: usize,
}

/// Reads the item's transcript line again. `Ok(None)` when the item is not one
/// text, or when its line no longer holds it.
pub fn item_text(page: &LifetimePage, row: usize) -> std::io::Result<Option<ItemText>>;
```

**Rules the signatures do not show**

- A tool result is the `tool_result` block with the item's `tool_use_id`, joined by `result_text`. A message is the text block with the item's `chars` and `preview`.
- Text: a value is marked wherever a run of the line equals it, on the lines its `Place::Line` parts name.
- JSON: `pretty_json` puts one scalar on a line, so walk the lines with a stack of keys by indent, and compare each scalar with the values of the part whose field is that path. Parse the scalar first: `71.40` is printed as written, and its value is `71.4`. The marked range is the scalar without its quotes.
- Only values with a match are marked.

- [ ] **Step 1: Write the failing tests**

| Test | Asserts |
|---|---|
| `text_lines_are_marked` | The Read result of `l-refs` has 4 lines. Line 1 marks `burst_limit`, line 2 marks `RATE_MAX` and `4096`, lines 3 and 4 mark nothing. |
| `json_fields_are_marked` | The report is `json`, and exactly one line has a mark: `Notice period`, with the range on those characters |
| `keys_and_other_fields_are_not_marked` | Inline JSON `{"a":{"x":"src/a.rs"},"b":["src/a.rs"],"src/a.rs":1}` with a trace whose part is `a.x`: only the scalar in `a.x` is marked |
| `escaped_and_wide_text_keeps_its_ranges` | Inline JSON with `"é \"src/b_1\" 🙂"` as the value: the range is on character boundaries and covers the scalar as printed |
| `a_number_is_marked_as_written` | Inline JSON `{"pct":71.40}` with the value `71.4`: the range covers `71.40` |
| `text_blocks_are_joined_by_lines` | A result with two text blocks and an image between them has the second text on its own line, and the image adds nothing |
| `a_repeated_value_is_in_its_part_once` | A result with `b_11 and b_11` on one line: `Part::values` has one entry |
| `a_value_twice_on_a_line_is_marked_twice` | `b_11 and b_11` gives two marks in order |
| `a_missing_file_is_an_error` | A copy of `l-refs`, loaded and then deleted, gives `Err` |
| `a_changed_line_is_none` | The same copy with its lines replaced by `{}` gives `Ok(None)` |
| `the_system_prompt_is_not_one_text` | `Ok(None)` |

- [ ] **Step 2: Run, implement, run again.** All pass.
- [ ] **Step 3: Commit** as `Mark the referenced parts of an item's text (T-55)`.

---

### Task 3: Solid, pale and marks in Items (app)

**Files:**
- Create: `crates/micromanage-app/src/lifetime_marks.rs` with its tests
- Modify: `crates/micromanage-app/src/theme.rs`, `lifetime_items.rs`, `main.rs` (module), `docs/design/strings.yml`

**Interfaces:**
- Consumes: `Row::{pale_from, marks}`, `LifetimePage::trace`, `Cols`, `Paint`
- Produces:

```rust
// theme.rs: Tokens gets `hint` and `soft_hint`, with the values in tokens.md.

// lifetime_marks.rs
/// `kind_colour` mixed with the board: 40% for the system prompt and the tool
/// definitions, 34% for output, handbacks and notes, 30% for the rest.
pub fn pale(kind: Kind, t: &Tokens) -> Rgba;
/// A span cut where it turns pale: (steps, is pale).
pub fn split(steps: &Range<usize>, pale_from: Option<usize>) -> Vec<(Range<usize>, bool)>;
/// The x of each tick, once per pixel, over the steps on screen.
pub fn tick_xs(cols: &Cols, marks: &[usize]) -> Vec<f32>;
/// ◇ 10 px across: `board` inside, a 1.5 px `hint` line around it.
pub fn diamond(p: &mut Paint, x: f32, y: f32, t: &Tokens);
/// What a tooltip or box says: the last reference and "K of M values", or no
/// visible reference, or nothing new to trace. `None` when not recorded.
pub fn reference_lines(page: &LifetimePage, row: usize) -> Option<Vec<String>>;
```

**What changes on screen**

- `bar_canvas` paints each recorded span with `split`. A pale note is an outline in its pale colour. Marks go over the bar: ◇ at `cols.mid(step)`, or above 40 steps a 2 px `hint` tick from 3 px above the bar to 3 px below.
- `row_tip` gets `reference_lines` after the arrival line.
- The panel header has `◇ Blue ◇ is a hint` at the right, in `hint`, with `life.hint_help` as its tooltip. The legend gets `life.legend_faded` with a pale tool-result swatch, and `life.legend_refs` with ◇ or a tick. All three are left out when nothing is recorded.

**Strings**

| Key | Text |
|---|---|
| `life.ref_values` (new) | `%{k} of %{n} values` |
| `life.nothing_new` (new) | `Nothing new to trace: every value was already in the context` |
| `life.ref_values_least` (new) | `At least %{k} of %{n} values` |
| `life.ref_not_known` (new) | `No visible reference found, but an earlier step was not recorded` |
| `life.no_ref` | as it is |
| `life.hint_help` | Add: `Values are paths, identifiers, numbers and code names of at least 4 characters.` |

- [ ] **Step 1: Write the failing tests**

| Test | Asserts |
|---|---|
| `a_span_is_cut_where_it_turns_pale` | `split(&(1..4), Some(3))` is `[(1..3, false), (3..4, true)]`; `Some(1)` and `Some(0)` give one pale piece; `Some(4)`, `Some(9)` and `None` give one solid piece |
| `ticks_share_a_pixel` | 1,000 steps in 500 px, marked at every step: at most 500 xs, each different, in order |
| `every_outcome_has_its_text` | On `l-refs`: the Read result says step 3 and `3 of 4 values`, the output of step 3 says no visible reference, the Edit result says nothing new to trace; `s-solo` gives `None` |
| `the_help_states_the_minimum` | `life.hint_help` contains `4 characters` |

- [ ] **Step 2: Run, implement, run again.** All pass.
- [ ] **Step 3: Look at it** in the app, with `l-refs` and a `--long 400` session, light and dark, against images 10 and 10d. For references in the long session, give each `--long` result a value `mark_<n>`, and let every third call's input name the value from 1, 5 or 20 steps before. The committed fixtures do not change.
- [ ] **Step 4: Commit** as `Show visible references in the Items view (T-55)`.

---

### Task 4: The same in Stacked, the long chart and the motion (app)

**Files:**
- Modify: `crates/micromanage-app/src/lifetime_stack.rs`, `lifetime_motion.rs`

**Interfaces:**
- Consumes: `pale`, `diamond`, `reference_lines`, `StepFacts::pale`, `KindSize::pale`
- Produces: `bands` returns `(Kind, bool, f32, f32)`, where the `bool` is whether the band is pale. A kind's solid band is under its pale one.

**What changes on screen**

- A stack's part is pale when `pale_from <= step`. Fading for a selection applies on top of that. ◇ sits in the middle of a part, by decision 5.
- `part_tip` and `item_box` end with `reference_lines`, in `hint` when there is a reference. `TIP_H` grows to fit.
- `parts_canvas` uses the pale colour and moves each ◇ with its part.
- The long chart draws the pale bands. `kind_list` gets an indented line under each kind with a pale part: a pale swatch, `life.k_pale_part`, and its characters as a number that opens its lines. Notes in the chart use 30% for solid and 12% for pale.

- [ ] **Step 1: Write the failing tests**

| Test | Asserts |
|---|---|
| `bands_split_into_solid_and_pale` | For kinds with 100 result characters, 60 of them pale, the solid band is 40 high, the pale one is on top of it, and together they are as high as before |
| `a_band_with_nothing_pale_is_one_band` | No zero-height bands |
| `thin_parts_have_no_mark` | A part of 5 px gives no ◇, one of 6 px does, and a selected one of 2 px does |

- [ ] **Step 2: Run, implement, run again.** All pass.
- [ ] **Step 3: Look at it** against images 10b and 10c, and press S twice in the middle of a motion.
- [ ] **Step 4: Commit** as `Show visible references in Stacked and the long chart (T-55)`.

---

### Task 5: The opened item (app)

**Files:**
- Create: `crates/micromanage-app/src/lifetime_open.rs` with its tests
- Modify: `crates/micromanage-app/src/lifetime_step.rs`, `lifetime_view.rs`, `main.rs`, `docs/design/strings.yml`

**Interfaces:**
- Consumes: `item_text`, `ItemText`, `Trace`, `Match`, `Written`
- Produces: `Side::Item`; `LifetimeView::open_item` opens a tool result or a handback here, and any other item's line as before

```rust
/// One line under "Referenced later".
pub struct Later { pub step: usize, pub what: String, pub at: LineRef }
/// One per step and call or text, in order.
fn later(d: &Data, row: usize) -> Vec<Later>;
/// "4 of 12 lines" or "4 of 212 fields". `None` when nothing is new.
fn share(d: &Data, row: usize) -> Option<String>;
```

**The pane** (images 12 and 12b)

- Header: the item's name and Close.
- `life.in_line` with the size as a number, then `share` in `hint`, as a number that opens the item's line and every matched line.
- The text in a bordered box: a `gpui::list`, so that lines can wrap and only those on screen are laid out. Each line has its number. A line with a mark has a `soft_hint` ground, its values are underlined with dashes in `hint`, and at the right `◇ step 3`, or `◇ 4 steps` for several, with a tooltip that lists them. A line over 2,000 characters is cut with `detail.cut`.
- Under it, `life.refs_h`, or `life.did_with` for a handback, and one `Later` per line. The list scrolls on its own and takes at most 40% of the pane. With no reference it says `life.no_ref` or `life.nothing_new`.
- When `item_text` fails, the pane says `life.read_failed`. When it gives `None`, the item's line opens as before.
- When the step changes, the opened item closes, like an opened line does now. Closing a line that was opened from "Referenced later" returns to the item.

**The step card** gets a `life.sel_h` part above New when an item is selected: its name, `reference_lines`, and an Open button for a tool result or a handback.

**New strings:** `life.ref_steps` `%{count} steps`, `life.open_selected` `Open`, `life.own_text` `Text`.

- [ ] **Step 1: Write the failing tests**

| Test | Asserts |
|---|---|
| `later_lists_each_call_once` | The Read result of `l-refs`: step 1 text, step 2 Edit. Two values in the same text give one entry. |
| `the_share_counts_lines_or_fields` | `2 of 3 lines` for the Read result, `1 of 3 fields` for the report, `None` for the Edit result |
| `only_results_and_handbacks_open_here` | For each kind of row, which side `open_item` picks |
| `a_closed_line_goes_back_to_the_item` | The side after Close is `Item` when the line came from the item, and `Card` otherwise |

- [ ] **Step 2: Run, implement, run again.** All pass.
- [ ] **Step 3: Look at it** with `l-refs`, a handback, a 10,000-line result and a one-line result of 1 MB.
- [ ] **Step 4: Commit** as `Open an item with its referenced parts marked (T-55)`.

---

### Task 6: Documents, states and speed

**Files:**
- Modify: `docs/design/lifetime.md`, `docs/design/interactions.md`, `docs/design/widgets.md`, `docs/superpowers/specs/2026-12-23-lifetime-design.md`

- [ ] **Step 1: Check every state in the running app,** light and dark, with PrintWindow and PostMessage and the window off-screen: Items and Stacked, short and long; selected and not; hovered; a gap; after a compaction; an older run; the opened text result, JSON result and handback; nothing new; no visible reference.
- [ ] **Step 2: Measure in release** on `--long 400` and `--long 1000`, before and after: opening the page, and the longest frame while scrolling and while switching modes. Startup must not change. Stop and report if a page takes over 1 second or a frame over 33 ms.
- [ ] **Step 3: Update the documents.** The design file gets decisions 1, 2 and 5. `interactions.md` gets Open, O, the opened item and "Referenced later". The spec's "Differences" gets "nothing new to trace" as a solid bar.
- [ ] **Step 4: Run** the full checks and `bash scripts/check-deps.sh`, then commit as `Document visible references on the page and check their states (T-55)`.
