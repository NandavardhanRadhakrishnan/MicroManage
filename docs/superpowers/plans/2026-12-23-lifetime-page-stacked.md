# Lifetime page: Stacked mode and long agents, implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Without those skills, do the tasks in order, one at a time, and stop at the end of each for review. Read `CLAUDE.md` first: its hard rules apply here.

**Goal:** The Lifetime page can show the context as one stack per step, and agents with more than 40 steps fit on one screen in both modes.

**Architecture:** Core adds what the stacks need per step: characters by kind, and where the cache reach falls. The app gets three new files: the continuous step axis, the Stacked mode, and the motion between two layouts. `LifetimeView` keeps the mode, and every form shares the existing `Cols`.

**Tech Stack:** Rust 2024, GPUI, gpui-component, rust-i18n, Python 3 for one fixture option

**Spec:** `docs/superpowers/specs/2026-12-23-lifetime-design.md`. Design: `docs/design/lifetime.md`, images `10b-lifetime-stacked.png`, `10c-lifetime-400-steps.png` and `10d-lifetime-400-steps-items.png` in `docs/design/lifetime/`.

**Covers:** T-53 only.

## Not in this plan

| Left out | Task |
|---|---|
| ◇ marks, reference ticks, pale parts, "With no visible reference" rows, last visible reference in the tooltip and the box | T-55 |
| Handoff rows and view | T-56 |
| Flag bar and stepper | T-57 |

Do not draw disabled controls or empty legends for these.

## Decisions made here

The design leaves these open, or its images disagree with each other:

1. **Stacks follow prompt order, not strict arrival.** They are the same except when something early is replaced, such as the tool definitions. Prompt order keeps the cached part in one piece at the bottom, so the cache tick is exact.
2. **Above 40 steps, switching modes is instant.** 800 items over 400 steps would be about 160,000 moving pieces. The two long forms also have no pieces in common, because Stacked groups by kind.
3. **Sorting moves the rows at any length,** because only rows on screen before or after the sort are drawn.
4. **J and K also scroll the rows** to the first item new at that step, when sorted by arrival and no item is selected. This closes a gap left by T-52: in a long agent, the new items could be off screen.
5. **Stacked is off for a run with no recorded context,** as in `13c-not-recorded.png`. When only some steps are recorded, the others get a short dashed box and no total.
6. **Axis ticks are every 10, 50, 100, 500 or 1,000 steps,** whichever is the first to leave 48 px between labels. A 400-step agent gets the design's 50.
7. **The long Stacked chart uses the same plot area as Items.** The kinds list is 266 px and the value labels 64 px, which add up to the 330 px of the names. Nothing shifts when the mode changes.
8. **The cache strip is named in the legend,** not over the strip as in the image, where the label hides the first steps.
9. **"At 400 steps, Items groups the rows by kind" is not shown.** That text contradicts `lifetime.md`. Remove `life.long_note`.

## Global Constraints

- No AI calls, no network access. The same input gives the same output.
- The app computes no metric. Counts, sums, orders and names come from core. Turning a value into pixels is fine.
- `micromanage-core` depends on no UI crate. `bash scripts/check-deps.sh` passes.
- Every number on the page opens its transcript lines with `widgets::number`. Axis labels are not such numbers.
- Never write "unused", "wasted" or "ignored" in code, comments or UI text.
- UI text goes in `docs/design/strings.yml`. Colours and text sizes go only in `theme.rs`.
- Add every new app file to the `include_str!` list in `main.rs`'s tests.
- Steps are 0-based in code and 1-based on screen.
- Tests use committed fixtures and never read the real `~/.claude`.
- Before each commit: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.

## Review Focus

1. **More steps than pixels** (1,000 steps in a 700 px plot). No step gets a negative or endless width, and the bars show no gaps or seams. Task 2.
2. **Exactly 40 and 41 steps.** 40 keeps columns, 41 gets the axis. Task 2.
3. **S pressed again in the middle of the motion.** It turns back from where it is, without a jump. Task 4.
4. **Steps with no recorded context between recorded ones.** Stacked never draws them as an empty context. Tasks 1 and 3.
5. **A selected item that is not in the context at the selected step,** after J or K. Its box stays, and only the steps that hold it are outlined. Task 3.

## Files

| File | Responsibility |
|---|---|
| `crates/micromanage-core/src/lifetime_page.rs` | Characters by kind, cache reach in characters, cuts and compactions |
| `crates/micromanage-app/src/lifetime_axis.rs` (new) | Above 40 steps: ticks, marks, cache strip, whole-pixel steps |
| `crates/micromanage-app/src/lifetime_stack.rs` (new) | Stacked: scale, columns, ribbon, tooltip, item box, long chart |
| `crates/micromanage-app/src/lifetime_motion.rs` (new) | Progress and placing between two layouts |
| `crates/micromanage-app/src/lifetime_items.rs` | `Cols` above 40 steps, greyed rows, the title row |
| `crates/micromanage-app/src/lifetime_view.rs`, `shell.rs` | Mode, hover, S key, rows following J and K |
| `crates/micromanage-app/src/widgets.rs`, `history_chart.rs`, `theme.rs` | Disabled choices, a shared value step, two blended colours |
| `scripts/gen_fixtures.py` | Varied sizes and a cache cut in `--long` |
| `docs/design/*` | Text and behaviour |

---

### Task 1: What the stacks need (core)

**Files:**
- Modify: `crates/micromanage-core/src/lifetime_page.rs` and its tests

**Interfaces:**
- Produces:

```rust
impl Kind {
    /// From the bottom of a stack to the top.
    pub const STACK: [Kind; 7]; // System, Tools, Note, Message, Result, Handback, Output
}

// Added to StepFacts
/// Characters per kind, in `Kind::STACK` order. `None` when not recorded.
pub kinds: Option<[u64; 7]>,
/// Characters from the start of this step's prompt to the end of the item
/// the cache reached. `None` when the position is not known.
pub reach_chars: Option<u64>,

// Added to LifetimePage
/// Steps where the cache was cut short, and steps after a compaction.
pub cuts: Vec<usize>,
pub compactions: Vec<usize>,

#[derive(Debug, PartialEq)]
pub struct KindSize {
    /// `System` stands for the system prompt and the tool definitions.
    pub kind: Kind,
    /// How many items, with their lines.
    pub items: Traced<usize>,
    pub chars: Traced<u64>,
}

impl LifetimePage {
    /// The kinds in the context at a step, in stack order, without empty ones.
    pub fn kinds_at(&self, step: usize) -> Option<Vec<KindSize>>;
}
```

**Rules**

- `reach_chars` is `Some(0)` for `Reach::Nothing`. For `Through { item: Some(i) }` it adds the `chars` of `context.items` up to and including `i`. It is `None` when the step is not recorded, for `Unknown`, for `item: None`, and when `i` is not in this step's context.
- `kinds_at` gathers its sources when asked. Do not store them per step: 400 steps of 500 items would keep 200,000 of them.

- [ ] **Step 1: Write the failing tests**

| Test | Asserts |
|---|---|
| `kinds_add_up_to_the_context` | For each agent in `rows_match_items`' list and every step: `kinds` is `Some` exactly when `context` is `Ok`, and its sum equals `context.chars.value`. The same holds for the `chars` of `kinds_at`, and its `items` add up to `context.items.len()`. |
| `system_and_tools_are_one_entry` | `l-short` step 0: the first entry of `kinds_at` is `System` with 2 items, and no entry is `Tools` |
| `the_reach_is_a_place_in_the_prompt` | `l-cache`: step 1 equals the characters of its items up to step 0's marker, step 3 is `Some(0)`, step 4 is `None`. No step has more than its context's characters. |
| `a_gap_has_no_kinds` | `l-gaps` steps 1 to 3 have `kinds`, `reach_chars` and `kinds_at` all `None`. So does every step of `s-solo`. |
| `cuts_and_compactions_are_listed` | `l-cache` has `cuts == [3, 4]` and no compactions. `l-leave` has `compactions == [5]`. |

- [ ] **Step 2: Run** `cargo test -p micromanage-core lifetime_page`. It fails to compile.
- [ ] **Step 3: Implement.** Run again. All pass.
- [ ] **Step 4: Commit** as `Size each step's context by kind (T-53)`.

---

### Task 2: Items above 40 steps (app)

**Files:**
- Create: `crates/micromanage-app/src/lifetime_axis.rs`
- Modify: `lifetime_items.rs`, `lifetime_view.rs`, `main.rs`, `docs/design/strings.yml`

**Interfaces:**
- Consumes: `LifetimePage::{cuts, compactions}`, `Cols`
- Produces:

```rust
// lifetime_items.rs
/// Above this many steps, both modes use one continuous axis.
pub const LONG: usize = 40;
impl Cols {
    pub fn is_long(&self) -> bool; // count > LONG
    /// The whole pixels a step covers. Empty when an earlier step has them.
    pub fn pixels(&self, step: usize) -> std::ops::Range<i32>; // floor(x(step))..floor(x(step + 1))
}

// lifetime_axis.rs
/// The steps with a label: the first, then every 10, 50, 100, 500 or 1,000.
pub fn ticks(cols: &Cols) -> Vec<usize>;
/// ▼ and □ at their steps.
pub(crate) fn marks(d: &Data, cols: Cols, t: &Tokens) -> gpui::Div;
/// Tick labels, with the selected step's in `readout`.
pub(crate) fn labels(cols: Cols, selected: usize, t: &Tokens) -> gpui::Div;
/// The share of each step's prompt read from the cache.
pub(crate) fn cache_strip(d: Arc<Data>, cols: Cols, t: Tokens) -> impl IntoElement;

// lifetime_view.rs
/// The row J and K bring into view: the first new one. None when an item is
/// selected or the rows are sorted by size.
fn row_to_show(order: Order, item: Option<usize>, new: Option<&[usize]>) -> Option<usize>;
```

**Rules**

- With more than `LONG` steps, `Cols::new` gives `col = width / count` and `scroll = 0`. Up to `LONG` it does what it does now.
- `ticks` skips a label closer than 48 px to the first one. The number shown is a multiple of the step size, so index 49 shows "50".

**Layout,** from `10d-lifetime-400-steps-items.png`

- **Header,** the same `HEAD_H`: marks, then tick labels, then a 14 px cache strip. Each step of the strip is filled from the bottom in `k_sys` over `rule`, by `read / prompt`. A click anywhere on it selects the step.
- **Rows:** grid lines only at ticks. Bars use `Cols::pixels`, and a span is never thinner than 1 px.
- **Selected step:** a 2 px `fill_hl` line at the step's middle, through the header and every row, in place of the frame.
- **Not in the context** at the selected step: the name and size are `ink_muted`. When that step is not recorded, no row is greyed.
- **Title row:** after Sort, `life.n_items` with every row, then `life.alive_at` when the step is recorded. Both are `number`s: the first opens every row's sources, the second those of the step's items.
- **Legend:** adds the strip, ▼ and □, each only when present.
- **J and K** scroll to `row_to_show` with `ScrollStrategy::Center`, which leaves a row that is already visible where it is. This applies at any length.

**Strings** (under `life:`)

| Key | Text |
|---|---|
| `leg_cut` | Cache cut short |
| `leg_compact` | Context compacted |

- [ ] **Step 1: Write the failing tests**

| Test | Asserts |
|---|---|
| `forty_steps_still_scroll` | `Cols::new(640., 40, 0.)` is not long with `col == 64.`. `Cols::new(640., 41, 99.)` is long with `scroll == 0.` and `visible() == 0..41`. |
| `steps_cover_every_pixel_once` | For 41, 400 and 1,000 steps in 700 px: the `pixels` of consecutive steps meet exactly, start at 0, and end at 700, give or take 1 |
| `a_click_finds_its_step` | For 400 steps in 700 px, `step_at(x(s) + col / 2.) == Some(s)` for every `s` |
| `ticks_leave_room` | In 700 px: 400 steps give indices `[0, 49, 99, …, 399]`, 60 steps give `[0, 9, 19, …, 59]`, and 1,000 steps are labelled every 100 |
| `new_rows_come_into_view` | `row_to_show(Arrival, None, Some(&[7, 8])) == Some(7)`. It is `None` when sorted by size, with an item selected, and with no new items. |

- [ ] **Step 2: Run** `cargo test -p micromanage-app lifetime`. It fails to compile.
- [ ] **Step 3: Implement.** Run the workspace tests. All pass, including the existing `Cols` tests.
- [ ] **Step 4: Commit** as `Fit an agent of any length into the Items view (T-53)`.

---

### Task 3: Stacked, up to 40 steps (app)

**Files:**
- Create: `crates/micromanage-app/src/lifetime_stack.rs`
- Modify: `lifetime_items.rs`, `lifetime_view.rs`, `shell.rs`, `widgets.rs`, `history_chart.rs`, `theme.rs`, `main.rs`, `docs/design/strings.yml`

**Interfaces:**
- Consumes: `StepFacts::{kinds, reach_chars}`, `LifetimePage::peak`, `Cols`
- Produces:

```rust
// widgets.rs: `segmented` gains `enabled: impl Fn(usize) -> bool`. A choice
// that is not enabled has opacity 0.45 and no click.

// history_chart.rs: the loop at the end of `value_step`
pub fn count_step(max: f64) -> f64;

// theme.rs
/// `c` over `board`, keeping `share` of it.
pub fn blend(c: Rgba, share: f32, t: &Tokens) -> Rgba;

// lifetime_view.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode { #[default] Items, Stacked }
impl LifetimeView {
    /// S and the toggle. Does nothing when no step is recorded.
    pub fn toggle_mode(&mut self, cx: &mut Context<Self>);
}

// lifetime_stack.rs
/// Characters to pixels in a plot `h` high, with 24 px above for the totals.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scale { pub max: u64, pub h: f32 }
impl Scale {
    pub fn y(&self, chars: u64) -> f32; // y(0) == h, y(max) == 24
    pub fn lines(&self) -> Vec<u64>;    // multiples of count_step, up to max
}
/// One item in one step's stack.
#[derive(Debug, Clone, PartialEq)]
pub struct Part { pub row: usize, pub chars: std::ops::Range<u64> }
/// Bottom to top. `None` when the step is not recorded.
pub fn stack(page: &LifetimePage, step: usize) -> Option<Vec<Part>>;
/// The step and row under a point of the plot.
pub fn hit(page: &LifetimePage, cols: &Cols, scale: &Scale, x: f32, y: f32) -> Option<(usize, usize)>;
/// The left and right edges of a step's stack: the middle 57% of its column.
pub fn stack_x(cols: &Cols, step: usize) -> (f32, f32);
impl LifetimeView {
    pub(crate) fn render_stacked(&self, d: &Arc<Data>, cx: &mut Context<Self>) -> AnyElement;
}
```

**Behaviour**

- **Toggle:** Items and Stacked sit before Sort in the title row. S does the same. In Stacked, Sort is shown but not enabled. With `Recorded::Nothing`, Stacked is not enabled. A page always opens in Items.
- **Header:** the same step header as Items, without "Item" and "Size, chars". Clicking, scrolling sideways, J and K work the same.
- **Stacks** are one canvas over the visible steps. Parts 3 px high or more leave 1 px of `board` at the top. Notes are outlined.
- **Total** above each stack: `context.chars` as a `number`, in `Caption`.
- **Value lines** in `rule` at `Scale::lines`, labelled at the right end of the names' space.
- **Cache reach:** a 2 px `ink` line at `reach_chars`, 9 px wider than the stack on each side. It is left out when `None`.
- **A step that is not recorded:** a box 24 px high at the bottom, dashed `fill_hl` on `soft_hl`, with no total.
- **Selected step:** the same frame as in Items, down to the bottom of the plot.
- **Selected item:**
  - a 2 px `ink` outline in every step that holds it
  - a ribbon of `fill_hl` at 26% between neighbouring recorded steps, following both edges
  - every other part blended to 45%
  - a box at the top of the names' space: `life.sel_h`, swatch and name, `life.sel_size`, and its steps
- **No item selected:** the box holds `life.sel_none`.
- **Its steps** run from the first to the last recorded step of `Row::spans`: `sel_span`, or `sel_span_one` for a single step. Add `sel_span_gaps` when a span between them is not recorded.
- **Clicking a part** calls `select_item`. Clicking elsewhere in the plot does nothing.
- **Hovering a part** gives it a 2 px `fill_hl` outline and shows a 260 px box: name, `life.tt_step`, `life.tt_arrived`, then `tt_parts` and `tt_thinking` when they apply. The box goes above the part, or below it when there is no room, and stays inside the plot. Redraw only when the hovered part changes. Leaving the plot, scrolling and changing step clear it.
- **Shortcuts panel:** adds S.

**Strings**

| Key | Text |
|---|---|
| `life.sel_span_one` | In the context at step %{a} |
| `life.sel_span_gaps` | Some of these steps were not recorded |
| `keys.mode` | S |
| `shortcuts.mode` | Switch between Items and Stacked |

- [ ] **Step 1: Write the failing tests**

| Test | Asserts |
|---|---|
| `a_stack_is_as_tall_as_its_context` | For every recorded step of the lifetime fixtures: parts start at 0, each starts where the one before ends, and the last ends at `context.chars.value` |
| `a_gap_is_not_an_empty_stack` | `stack` of `l-gaps` step 1 is `None` |
| `the_scale_leaves_room_for_totals` | `Scale { max: 125_308, h: 500. }`: `y(0) == 500.`, `y(125_308) == 24.`, `lines() == [50_000, 100_000]`. With `max: 0`, every `y` is finite. |
| `a_point_finds_its_part` | In `l-short`, the middle of every part at least 1 px high gives that step and row. Above the stack, beside it and in a gap step give `None`. |
| `count_steps_match_token_steps` | `count_step(617_365.) == 200_000.`, and `value_step(Metric::TotalTokens, 517_980.)` is still `200_000.` |
| `the_steps_of_an_item_are_named` | A pure helper `span_text(&Row) -> String`: in `l-gaps`, the first prompt names steps 1 to 5 and says some were not recorded. An item with a single step uses `sel_span_one`. |

- [ ] **Step 2: Run, implement, run again.** All workspace tests pass.
- [ ] **Step 3: Run** `cargo run -p micromanage-app -- --smoke`. It exits with 0.
- [ ] **Step 4: Commit** as `Stack each step's context (T-53)`.

---

### Task 4: Motion between the layouts (app)

**Files:**
- Create: `crates/micromanage-app/src/lifetime_motion.rs`
- Modify: `lifetime_view.rs`, `lifetime_items.rs`, `lifetime_stack.rs`, `main.rs`

**Interfaces:**
- Consumes: `Mode`, `Order`, `Cols`, `stack`, `stack_x`, `Scale`
- Produces:

```rust
pub const LENGTH: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Change {
    /// Towards `LifetimeView::mode`.
    Mode,
    /// From this order and scroll offset to the view's.
    Sort { rows: Arc<Vec<usize>>, scroll: f32 },
}
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Motion { pub change: Change, pub start: Instant }
impl Motion {
    /// 0 to 1, slow at both ends. `None` when it is over.
    pub fn progress(&self, now: Instant) -> Option<f32>;
    /// The same motion the other way, from where it is now.
    pub fn turned(self, now: Instant) -> Motion;
}
/// `p` in 0..=1. `ease(1 - p) == 1 - ease(p)`.
pub fn ease(p: f32) -> f32;
/// The list's offset that centres row `ix`, within its ends.
pub fn centred(ix: usize, rows: usize, height: f32) -> f32;
```

**Behaviour**

- `toggle_mode` starts a `Change::Mode` up to `LONG` steps, or turns a running one. Above `LONG`, and when `cx.reduce_motion()` is true, the switch is instant.
- **During a mode change** one canvas draws every item of every visible step. Each moves in a straight line, by eased progress, between its place in its row and its place in the stack. Its row's place uses the list's scroll offset, so rows that are off screen come from outside. Bars that are not recorded are left out, and names, totals, value lines and cache ticks appear when the motion ends. The step header stays.
- **Sorting** starts a `Change::Sort`. It draws, at moving tops, only the rows that are on screen before or after. The new offset is `centred` on the selected item, or unchanged without one. It is set on the list at once, in place of `scroll_to_item`.
- Selecting, scrolling, J, K, resizing and changing the data end a motion at once.
- While a motion runs, `render` calls `window.request_animation_frame()`. When none runs, no frame is asked for.

- [ ] **Step 1: Write the failing tests**

| Test | Asserts |
|---|---|
| `progress_runs_once` | At `start` it is 0, at 250 ms it is 0.5, and at 500 ms it is `None` |
| `ease_is_even` | `ease(0.) == 0.`, `ease(1.) == 1.`, it never decreases over 100 steps, and `ease(1 - p)` is within 1e-5 of `1 - ease(p)` |
| `turning_back_does_not_jump` | For a motion turned at 125 ms, `progress` right after is within 1e-3 of 1 minus the progress before |
| `centring_stays_inside_the_list` | With 100 rows in 440 px: row 0 gives 0, row 50 gives 891, and row 99 gives 1,760. With 5 rows, every row gives 0. |

- [ ] **Step 2: Run, implement, run again.** All workspace tests pass.
- [ ] **Step 3: Commit** as `Move items between their rows and their stacks (T-53)`.

---

### Task 5: Stacked above 40 steps (app)

**Files:**
- Modify: `lifetime_stack.rs`, `lifetime_axis.rs`, `docs/design/strings.yml`

**Interfaces:**
- Consumes: `LifetimePage::{kinds_at, cuts, compactions}`, `StepFacts::{kinds, reach_chars}`, `Cols::pixels`, `lifetime_axis::{marks, labels}`, `Scale`
- Produces: `render_stacked` draws the long form when `cols.is_long()`

**Layout,** from `10c-lifetime-400-steps.png`

- **Left, 266 px:** `life.long_kinds`, then one line per `kinds_at` entry: swatch, `kind_label`, `life.n_item` or `life.n_items`, and characters. Then `life.long_total` with `context.chars`. Counts and characters are `number`s. When the step is not recorded, one `life.nr` tag takes the place of the lines and the total.
- **Under the list:** the selected item's box from Task 3, only when an item is selected.
- **Value labels** in the next 64 px, then the plot.
- **Chart:** one canvas. Each step's `kinds` are stacked in `Kind::STACK` order over `Cols::pixels`, so neighbours meet without a seam. Notes are filled with `blend(ink_muted, 0.3)`, because an outline per step would be solid.
- **Cache reach:** a 1.5 px `ink` line along `reach_chars`, joined between neighbouring steps and broken where it is `None`.
- **Steps not recorded:** one dashed box per run of them, as in Task 3.
- **Selected step:** the 2 px line of Task 2.
- **Under the plot:** `labels`, then `marks`, then a line for each kind of mark that is present. With one, it is `cut_title` or `long_compact`. With more, it is `long_cuts` or `long_compacts`. These are `number`s: a cut opens its `cache.sources`, a compaction its line.
- **A click** in the plot or on the labels selects the step. J, K and S work as before. Sort is not shown.

**Strings** (under `life:`)

| Key | Text |
|---|---|
| `long_compact` | Context compacted before step %{step} |
| `long_cuts` | Cache cut short at %{count} steps |
| `long_compacts` | Context compacted %{count} times |

- [ ] **Step 1: Write the failing tests.** They need no long fixture: the helpers take plain values. Task 6 checks the drawing at 400 steps.

| Test | Asserts |
|---|---|
| `bands_cover_the_stack` | A pure helper `bands(&[u64; 7], &Scale) -> Vec<(Kind, f32, f32)>` leaves out empty kinds, starts at `y(0)`, ends at `y(sum)`, and leaves no gap between bands |
| `the_reach_breaks_at_unknown_steps` | A pure helper `reach_runs(&[Option<u64>]) -> Vec<Range<usize>>` gives `[0..2, 3..4]` for `[Some, Some, None, Some]` and nothing for all `None` |
| `gaps_are_one_box_each` | A pure helper `gap_runs(&LifetimePage) -> Vec<Range<usize>>` gives `[1..4]` for `l-gaps` and nothing for `l-short` |
| `mark_lines_count_themselves` | A pure helper `mark_text(kind, steps: &[usize]) -> Option<String>` is `None` for no steps, names step 188 for `[187]`, and says 2 for two steps |

- [ ] **Step 2: Run, implement, run again.** All workspace tests pass.
- [ ] **Step 3: Commit** as `Chart a long agent's context by kind (T-53)`.

---

### Task 6: Check in the running app, and document

**Files:**
- Modify: `scripts/gen_fixtures.py`, `docs/design/lifetime.md`, `interactions.md`, `widgets.md`, `strings.yml`, `docs/superpowers/specs/2026-12-23-lifetime-design.md`

- [ ] **Step 1: Make `--long` realistic.** Step n's result is `200 + (n * 2657) % 6800` characters. A quarter of the way in, one step reads 0 from the cache. The compaction stays halfway. Running the script without `--long` still gives no diff under `tests/fixtures`.
- [ ] **Step 2: Check each state in the app.** Set `CLAUDE_CONFIG_DIR` to a fixture folder and `LOCALAPPDATA` to a throwaway one. Keep the window off-screen with `WS_EX_NOACTIVATE`. Capture it with `target/ui-check/shot.ps1`, and drive it with `click.ps1` and `keys.ps1`. Never copy the screen or use SendKeys.

| State | Where |
|---|---|
| Stacked with an item selected and a part hovered, light and dark | `l-short` |
| Cache reach at an item, at nothing, not known | `l-cache` |
| Items that left, a compaction | `l-leave` |
| Steps not recorded, with the ribbon broken there | `l-gaps` |
| Stacked not enabled, and S does nothing | `s-solo` |
| Mid-motion for a mode change and a sort | `l-short` |
| 40 steps and 41 steps | `--long 40`, `--long 41` |
| Items and Stacked at 400 steps, both orders, light and dark | `--long 400` |
| 1280×800: nothing overlaps | `l-parent`, `--long 400` |

- [ ] **Step 3: Measure 400 steps and 1,000 steps** in a release build. Report the time from click to first content, and the longest frame while holding J, scrolling, switching modes and sorting. A frame over 16 ms is a finding to report, not to hide.
- [ ] **Step 4: Measure startup** before Task 1 and now, on the same folder. It must not change.
- [ ] **Step 5: Update the documents.**
  - `lifetime.md`: remove "Until the continuous axis is built…", and add decisions 1, 2, 5, 6 and 8
  - `interactions.md`: S, clicking the axis, hovering a part, and J and K moving the rows
  - `widgets.md`: the Lifetime row gains the stacks and the long charts
  - the Lifetime spec, "Differences from the design files": decisions 1 and 9
  - `strings.yml`: remove `long_note`
- [ ] **Step 6: Run the full set** from Global Constraints and `bash scripts/check-deps.sh`. Commit as `Document Stacked and long agents and check their states (T-53)`.
