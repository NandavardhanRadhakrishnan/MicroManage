# Widgets

Widget names were checked against the gpui-component repository on 2026-12-20 (version 1.0.0 in its `Cargo.toml`). The spec describes it as 0.x, so recheck the version when the workspace is created.

## Shared parts

| Part | Source |
|---|---|
| Window frame and navigation | `TitleBar`, `TabBar` with the `Underline` variant |
| Status bar | `StatusBar` |
| Split panels | `h_resizable`, `v_resizable` |
| Tables | `DataTable` with a `TableDelegate` |
| Buttons, boxes, choices | `Button`, `Checkbox`, `Switch` or `ToggleGroup`, `RadioGroup` |
| Dropdowns | `Select`. The previous and next arrows are two added buttons. |
| Shortcut hints | `Kbd` |
| Tags | `Tag`, with a dashed border added for unknown states |
| Number affordance | One small custom element, built on a clickable `div` with a dotted underline. Use it in every table cell. |
| Split bar, table size | One small custom-painted element. Four rectangles, one of them hatched. |

GPUI can fill a shape with diagonal stripes through `pattern_slash`. Check that its angle and spacing match the waiting hatch before painting the stripes by hand.

## By screen

| Screen | Standard widgets | Custom-painted |
|---|---|---|
| 01 Awaiting sign-off | `DataTable` for sessions and for subagents, `Checkbox`, `Switch`, virtual list for the last lines | None |
| 02 Run breakdown | `DataTable` for tokens, `TabBar` for per agent and per turn, `Select` | **Split strip** and **waterfall** |
| 03 Agent history | `DataTable` for runs and for "In selection vs rest", `Select`, `ToggleGroup` | **Heatmap** with drag selection, **trend chart**, count bars |
| 04 Delegation inspector | Text panels for brief and handback, virtual list with variable row heights for the actions, `Tag`, `Checkbox` | None |
| 05 Before / after | `DataTable` for measures and unknown versions, `Diff` for the definition, `Select`, `RadioGroup` | **Run strip plot** (one dot per run) |
| 06 Search | `Input` for the query, `BarChart` for the histogram, virtual list for expandable results, `List` for fields | Drag selection on the histogram |
| 07 Source view | `DataTable` for the calculation, virtual list for transcript lines | None |
| 08 Settings | `Input`, `NumberInput`, `DataTable`, `RadioGroup`, `Switch` | None |
| 09 Runs | `DataTable`, `Select` | Split bar in a cell |
| Empty | `Empty` or a plain column of text, `Button` | None |
| Indexing | `Progress`, `DataTable` | None, unless the segmented bar is kept |

`Diff` colours added and removed lines. Override both with the highlight and `ink-muted`.

The trend chart is custom because it combines two lines, run dots, version markers and a selection colour on the heatmap's time axis. `LineChart` covers only the two lines.

## Waterfall

**Layout**

- The name column is 328 px wide. The plot fills the rest, with 16 px of space on the right.
- Every row is 18 px. Agent rows have a `panel` tint at 55%. Tool rows have none.
- Rows follow spawn order, depth first. Each level is indented 14 px. From level 8, print the depth as a number and stop indenting.
- An agent row shows all four categories on one line. Expanding it adds one row per tool, in order of first use.
- Only visible rows are painted. The axis stays fixed while rows scroll.

**Axis**

- Pick the smallest labelled step from 1, 2, 5, 10, 15 and 30 s, then 1, 2, 5, 10, 15 and 30 min, then 1 h, that keeps labels at least 90 px apart.
- Draw a fainter line halfway between labels.
- The first label aligns left and the last label, the run's end, aligns right. Skip any label that would touch the last one.

**Bars**

- The left edge is `(start − view start) / view length × plot width`.
- The minimum width is 2 px. Other is at least 4 px so that its outline is visible.
- Paint in this order: grid, model, waiting, other, tools, markers, labels, selection outline.
- When calls in one row are closer than 4 px, draw one striped bar. Clicking it lists the calls.

**Labels on waiting bars**

- Try "Waiting on coordinator 00:32:34", then "coordinator 32:34", then "32:34". Use the first that fits with 13 px of hatch on each side. If none fits, draw no label.
- The label sits on a solid `board` background, centred on the bar.

**Markers**

| Mark | Meaning |
|---|---|
| 1 px vertical line at the start of a child row | Spawn |
| 7 px open square | Handback |
| 7 px filled square | Message from the parent |
| Dashed line to the right edge | Not finished. The label gives the time of the last line. |

**Long runs**

Above the waterfall, an overview plots calls started per 30 s for the whole run. Its box marks the visible range. Show it when the waterfall is zoomed in, or when the run has more than 200 calls.

## Heatmap

- Columns are equal time buckets. The mockup has 28 columns of 2 days. Choose the bucket so that columns are 24 to 40 px wide.
- Rows are 11 wall-time ranges with edges at 0, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48 and 64 minutes. Labels sit on the edges. For tokens, use the same kind of widening steps.
- A run on an edge belongs to the row above it.
- Cells share borders drawn with `grid`. Empty cells have no fill and no text.
- Dragging snaps to whole cells. The selection is a 2 px `readout` outline with 7 px square corner handles.
- The trend chart below shares the same left edge, right edge and time scale.

## Trend chart

- The weekly median is a solid line with filled 7 px squares. The weekly p90 is a dashed line with open squares.
- Each run is a 5 px square in `ink-muted`. Selected runs are 7 px squares in `readout`.
- A dashed vertical line marks each definition commit, with its short hash beside it.
- A week with no runs leaves a gap in both lines.

## Run strip plot

- There is one 40 px row per version on a shared time axis. Dots are 5 px squares, shifted up or down by a fixed pattern so that close dots stay visible.
- The median is a solid 3 px bar, and the p90 is an outlined 3 px bar.
