# Widgets

Widget names were checked against the gpui-component repository on 2026-12-20 (version 1.0.0 in its `Cargo.toml`). The spec describes it as 0.x, so recheck the version when the workspace is created.

## Shared parts

| Part | Source |
|---|---|
| Window frame and navigation | `TitleBar`, `TabBar` with the `Underline` variant |
| Bottom bar | `StatusBar` |
| Columns | A `Split` from `pane.rs` on gpui-component's `resize_handle`. See [Resizable panes](#resizable-panes). |
| Tables | `DataTable` with a `TableDelegate` |
| Buttons, boxes, choices | `Button`, `Checkbox`, `Switch` or `ToggleGroup`, `RadioGroup` |
| Dropdowns | `Select`. The previous and next arrows are two added buttons. |
| Shortcut hints | `Kbd` |
| Flags and unknown states | `Tag`, with a dashed border added for unknown states |
| Text | rust-i18n with `strings.yml` as the locale file |
| Number affordance | One small custom element. Use it in every table cell. It needs to know when its row is hovered. |
| Split bar, table size | One small custom-painted element. Four rectangles, one of them hatched. |

GPUI can fill a shape with diagonal stripes through `pattern_slash`. Check that its angle and spacing match the waiting hatch before painting the stripes by hand.

## By screen

| Screen | Standard widgets | Custom-painted |
|---|---|---|
| 01 Awaiting sign-off | `DataTable`, `Checkbox`, `Switch`, a list for the last lines | None |
| 02 Run breakdown | `DataTable` for tokens, `TabBar`, `Button` for the zoom controls | **Split bar**, **timeline**. A selected bar opens in the [detail pane](#line-detail-pane). |
| 03 Agent history | `DataTable` for runs, `Select`, `ToggleGroup`, `TabBar` | **Heatmap** with drag selection, **trend chart**, count bars |
| 04 Delegation inspector | Text for brief and handback, `DataTable` for the actions, `Tag` | None |
| 05 Before / after | `Diff` for the definition, `DataTable`, `TabBar`, `Select`, `ToggleGroup` | **Run strip plot** (one dot per run), paired bars |
| 06 Search | `Input`, `BarChart`, virtual list for expandable results | Drag selection on the histogram, count bars in the field list |
| 07 Source view | `DataTable` for the parts, virtual list for transcript lines, the [line detail pane](#line-detail-pane) | None |
| 08 Settings | `Input`, `NumberInput`, `DataTable`, `RadioGroup`, `Switch` | None |
| 10 Lifetime | `ToggleGroup` for the mode and the order, `Button`, virtual lists for the items, the prompt and an opened item's text, the [line detail pane](#line-detail-pane) | **Item bars**, one canvas per visible row. **Stacks**, one canvas for all steps. Only the visible columns are painted. Above 40 steps, the **step axis** with its cache strip, and the **chart by kind**. The moves between modes and orders. All ◇ of a row or a plot are one path. |
| 09 Runs | `DataTable`, `Select` | Split bar in a cell, scaled to the longest run |
| Empty | A plain column of text, `Button` | None |
| Indexing | `Progress` | None, unless the segmented bar is kept |

`Diff` draws red and green lines already. Set its colours to the diff tokens and turn on word highlights.

The trend chart is custom because it combines two lines, run dots, commit markers and a drag selection. `LineChart` covers only the two lines.

## Timeline

**Layout**

- The name column is 250 px wide, or 290 px for deep runs, until the user drags it. The plot fills the rest.
- Agent rows are 30 px and tool rows are 22 px.
- Rows follow spawn order, depth first. Each level is indented 16 px. From level 8, print the depth as a number and stop indenting.
- Agents start closed, except the subagent with the longest wall time. Opening one adds one row per tool, in order of first use.
- Only visible rows are painted. The axis stays fixed while rows scroll.

**Axis**

- Pick the smallest step from 1, 2, 5, 10, 15 and 30 s, then 1, 2, 5, 10, 15 and 30 min, then 1 h, that keeps labels at least 90 px apart.
- The first label aligns left and the last label, the run's end, aligns right. Skip any label that would touch the last one.

**Bars**

- The left edge is `(start − view start) / view length × plot width`.
- The minimum width is 2 px. Other is at least 4 px so that its outline is visible.
- Paint in this order: grid, model, waiting, other, tools, markers, labels, selection outline.
- When two calls in one row would touch, draw them as one bar. The detail pane lists the calls.

**Labels on waiting bars**

- Try the full text, such as "Waiting on coordinator 32:34", then only the time. Use the first that fits with about 15 px of hatch on each side. If neither fits, draw no label.
- The label sits on a solid `board` background, centred on the visible part of the bar.

**Markers**

| Mark | Meaning |
|---|---|
| 9 px open square | Handback |
| 9 px filled square | Message from the parent |
| Dashed amber line to the right edge | Not finished. The label gives the time of the last line. |

**Long runs**

An overview above the timeline plots calls started per 30 s for the whole run. The visible range is amber inside an outlined box. Show the overview when the timeline is zoomed in, or when the run has more than 200 calls. It is 46 px high in runs with more than 200 calls and 28 px high in others.

**Zoomed in**

- The view is a start and a length in milliseconds. Every position comes from these two values, so fitting only sets them and repaints. [`interactions.md`](interactions.md#zooming-the-timeline) has the rules for choosing them.
- A bar that runs past an edge is cut there. Its label is centred on the part that is visible and still gives the full duration.
- A row with nothing in view keeps its place and stays empty, so rows do not jump while zooming.
- The zoom buttons are 24 px high with a 1 px `ink-muted` outline and use `--text-data`.

## Resizable panes

Every separator between two panes can be dragged. Each `Split` in `crates/micromanage-app/src/pane.rs` gives one pane a size and lets the other take the rest.

| Screen | Separator | Sized pane | Default | Minimums (sized / other) |
|---|---|---|---|---|
| 01 Awaiting sign-off | Table, details | Details | 470 px | 300 / 360 px |
| 02 Run breakdown | Timeline, tokens | Tokens | 250 px | 120 / 180 px |
| 02 Run breakdown | Names, plot | Name column | 250 px, 290 px for deep runs | 140 / 240 px |
| 02 Run breakdown | Timeline and tokens, detail pane | Detail pane | 440 px | 320 / 560 px |
| 07 Source view | Parts, lines | Parts | 410 px | 240 / 420 px |
| 07 Source view | Lines, line detail | Line detail | 520 px | 320 / 420 px |
| 10 Lifetime | Items, step card | Step card | 340 px | 260 / 560 px |
| 10 Lifetime | Items, prompt, output or line | The pane | 520 px | 320 / 460 px |
| 03 Agent history | Charts, selection panel | Selection panel | 430 px | 320 / 480 px |
| 03 Agent history | Charts and panel, runs table | Runs table | 300 px | 120 / 260 px |

- The handle is gpui-component's `resize_handle`, a 9 px band centred on the separator. Between panels it sits in the middle of the 12 px gap.
- At rest nothing is drawn, because the gap is the separator. On hover a 24 px bar in `frame` appears and the resize cursor shows. While held, the bar is 44 px and `readout`.
- The panel groups (`h_resizable`, `v_resizable`) are not used. They rescale every pane in proportion when the window changes size and give no way to reset one separator.
- When the window is too small for both sizes, the sized pane shrinks towards its minimum. The saved size comes back when the window grows again.
- New screens add their separators as a `Split` with its own key. Do not build a fixed split.
- When there are panes beyond the neighbour, as in the source view with the line detail pane open, the drag uses `Split::beside` to keep their width too. The separator then stops where the neighbour reaches its minimum instead of squeezing the panes beyond it.

## Line detail pane

One transcript line taken apart, on the right of the view that shows it clipped. It is `DetailPane` in `crates/micromanage-app/src/detail_pane.rs`, an entity any view can hold. The parsing is `micromanage_core::line_detail`, which returns a plain struct; the pane only draws it.

- The header gives the line number and a Close button. Under it are two tabs: **Parsed** and **Raw JSON**.
- Parsed has these sections, in order. A field the line does not have says "none".
  - **Line**: type, timestamp, agent (`agentId`, or "Main session"), file, line number, `uuid`, `parentUuid`, `message.id`.
  - **Model**, when the line has one.
  - **Content**: each block of `message.content` in order. `text` and `thinking` as plain text, `tool_use` with its name, id and input as indented JSON, `tool_result` with the id it answers, its content and an `is_error` mark. Any other block type is shown as indented JSON under its type.
  - **Usage**: input, output, cache read, cache write 5m and 1h. A line that does not split its cache writes shows one cache write row.
  - **Same message**: every line with this `message.id`, this one marked, and the last one marked as where the usage is counted. Each other line opens in the pane.
- Raw JSON is the whole line indented two spaces per level. It is formatted from the text, so keys keep the order of the line.
- A line whose type the parser does not know, or that fails the format rules, shows only the dashed "unparsed (version X)" tag, the reason, and the raw JSON. It is never partly parsed.
- A block is cut after 20,000 characters and the raw JSON after 60,000, with a note giving both counts.
- The body scrolls on its own. Opening another line scrolls it back to the top and keeps the tab.

**On the run breakdown (T-29)** the pane opens on the selected bar of the timeline, beside the timeline and the token tables. It replaces the popover the bars had before.

- A call shows its tool, agent, start and end (clock time and time into the run), duration, target, result (returned, returned an error, or no result) and whether the user was asked for permission. Then its lines: the `tool_use` line and the `tool_result` line, which also holds the permission answer.
- Calls drawn as one bar show the tool, agent and the span of all of them, then one section per call as above.
- A segment of an agent's row (model, tool, waiting or other time) shows its kind, agent, start, end and duration, then the lines that bound it: start, in between, end.
- Each line opens its line detail inside the pane. Back returns to the bar. "Open lines" opens the bar's lines in the source view.
- The view builds the pane's text (`SpanView`) from core's call and segment fields. It formats them and computes nothing.
- While the pane is open the token tables keep their columns and scroll sideways instead of squeezing the agent names.

## Heatmap

- Columns are equal time buckets. The mockup has 28 columns of 2 days. The bucket is the narrowest of 1, 2, 3, 6 and 12 hours, 1, 2 and 3 days, and 1, 2, 4 and 13 weeks that keeps cells at least 24 px wide, or as wide as the plot's height allows when that is less. Buckets start on UTC boundaries, and whole weeks start on a Monday, as the weekly trend does. Dates on both charts are UTC days.
- Rows are 11 wall-time ranges with edges at 0, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48 and 64 minutes. Labels sit on the edges. When a run reaches 64 minutes, the same steps continue above (96, 128, ...). For tokens, the edges are 0 and the eleven steps of the series 2, 3, 4, 6, 8, 12, ... that end at the first step above the largest run.
- Core computes the cells (`history::heatmap`); the app only chooses how many columns fit.
- A run on an edge belongs to the row above it.
- Cells are always square. Their side is the largest that fits the plot both ways, up to 40 px. The separator above the runs table sets the plot's height.
- Cells have a 2 px gap between them.
- Dragging snaps to whole cells. The selection has a 2 px `ink` outline. Selected cells use `fill-hl`, and all others use the grey steps.
- A press that moves less than 4 px is a click. It lists the cell's runs in the table (D-9).
- The outline is drawn only on the grid it was made on. After a change of metric or column width, the selected runs keep their colour without an outline.

## Trend chart

- The weekly median is a solid 2.5 px line and the weekly p90 is a dashed one, both in `fill-tool`.
- Each run is a 6 px square in `ink-muted`. Selected runs are 9 px squares in `fill-hl`.
- A dashed vertical line marks each definition commit, with its short hash beside it.
- A week with no runs leaves a gap in both lines.
- The plot has the same size as the heatmap, so switching tabs does not move anything.

## Run strip plot

- There is one 56 px row per version on a shared time axis. Dots are 6 px squares, shifted up or down by a fixed pattern so that close dots stay visible.
- The median is a solid 4 px bar. The first version is grey and the second is amber.
