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
| 02 Run breakdown | `DataTable` for tokens, `TabBar`, `Button` for the zoom controls | **Split bar**, **timeline** and its popover |
| 03 Agent history | `DataTable` for runs, `Select`, `ToggleGroup`, `TabBar` | **Heatmap** with drag selection, **trend chart**, count bars |
| 04 Delegation inspector | Text for brief and handback, `DataTable` for the actions, `Tag` | None |
| 05 Before / after | `Diff` for the definition, `DataTable`, `TabBar`, `Select`, `ToggleGroup` | **Run strip plot** (one dot per run), paired bars |
| 06 Search | `Input`, `BarChart`, virtual list for expandable results | Drag selection on the histogram, count bars in the field list |
| 07 Source view | `DataTable` for the parts, virtual list for transcript lines | None |
| 08 Settings | `Input`, `NumberInput`, `DataTable`, `RadioGroup`, `Switch` | None |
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
- When two calls in one row would touch, draw them as one bar. Its popover lists the calls.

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
- The popover sits above the selected bar, or beside it when there is no room above. It must not cover the bar or an agent name.
- The zoom buttons are 24 px high with a 1 px `ink-muted` outline and use `--text-data`.

## Resizable panes

Every separator between two panes can be dragged. Each `Split` in `crates/micromanage-app/src/pane.rs` gives one pane a size and lets the other take the rest.

| Screen | Separator | Sized pane | Default | Minimums (sized / other) |
|---|---|---|---|---|
| 01 Awaiting sign-off | Table, details | Details | 470 px | 300 / 360 px |
| 02 Run breakdown | Timeline, tokens | Tokens | 250 px | 120 / 180 px |
| 02 Run breakdown | Names, plot | Name column | 250 px, 290 px for deep runs | 140 / 240 px |
| 07 Source view | Parts, lines | Parts | 410 px | 240 / 420 px |

- The handle is gpui-component's `resize_handle`, a 9 px band centred on the separator. Between panels it sits in the middle of the 12 px gap.
- At rest nothing is drawn, because the gap is the separator. On hover a 24 px bar in `frame` appears and the resize cursor shows. While held, the bar is 44 px and `readout`.
- The panel groups (`h_resizable`, `v_resizable`) are not used. They rescale every pane in proportion when the window changes size and give no way to reset one separator.
- When the window is too small for both sizes, the sized pane shrinks towards its minimum. The saved size comes back when the window grows again.
- New screens and the line detail pane add their separators as a `Split` with its own key. Do not build a fixed split.

## Heatmap

- Columns are equal time buckets. The mockup has 28 columns of 2 days. Choose the bucket so that cells are 24 to 40 px wide.
- Rows are 11 wall-time ranges with edges at 0, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48 and 64 minutes. Labels sit on the edges. For tokens, use the same kind of widening steps.
- A run on an edge belongs to the row above it.
- Cells are always square. Their side comes from the panel width, and the panel's height follows from it.
- Cells have a 2 px gap between them.
- Dragging snaps to whole cells. The selection has a 2 px `ink` outline. Selected cells use `fill-hl`, and all others use the grey steps.

## Trend chart

- The weekly median is a solid 2.5 px line and the weekly p90 is a dashed one, both in `fill-tool`.
- Each run is a 6 px square in `ink-muted`. Selected runs are 9 px squares in `fill-hl`.
- A dashed vertical line marks each definition commit, with its short hash beside it.
- A week with no runs leaves a gap in both lines.
- The plot has the same size as the heatmap, so switching tabs does not move anything.

## Run strip plot

- There is one 56 px row per version on a shared time axis. Dots are 6 px squares, shifted up or down by a fixed pattern so that close dots stay visible.
- The median is a solid 4 px bar. The first version is grey and the second is amber.
