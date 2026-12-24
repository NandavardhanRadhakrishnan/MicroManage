# Tool outputs view

The Tool outputs view is a third tab on the Agents page, beside Heatmap and Trend. For one agent group it shows, per tool, how many outputs the tool returned, their size in characters, and how much of what they brought into the context the agent visibly used later. It answers `tool-outputs-brief.md` (24 December 2026).

The design is **version A, a tool table with a detail pane**. Version B, a tool-by-week grid, is on the canvas's "Tool outputs" page for comparison, but it is not part of this handoff. The canvas page also has the design note.

All texts are under `tools:` in [`strings.yml`](strings.yml). The view also uses a few `agents.*` and `life.*` keys, so this branch starts from `design/lifetime`. The HTML copies in [`export/`](export/) start with `Tools`. The view adds no tokens: it uses `hint` and `soft-hint` from Lifetime.

## Images

All images are 1440×900 unless marked.

| What | Image |
|---|---|
| code-reviewer, everything summarised, the tool list | [tool outputs](tool-outputs/03c-tool-outputs.png), [dark](tool-outputs/03c-tool-outputs.dark.png), [1280×800](tool-outputs/03c-tool-outputs.1280x800.png) |
| A text tool opened (Read) | [text tool](tool-outputs/03d-text-tool.png) |
| A JSON tool opened (`mcp__ci__coverage_report` in test-writer) | [JSON tool](tool-outputs/03e-json-tool.png) |
| Summarising: 41 of 124 transcripts, 2 failed and named | [summarising](tool-outputs/03f-summarising.png) |
| A tool with 2 outputs | [two outputs](tool-outputs/03g-two-outputs.png) |
| A group whose runs are all older, every outcome not known | [not known](tool-outputs/03h-not-known.png) |
| A group with no tool outputs | [no tool outputs](tool-outputs/03i-no-tool-outputs.png) |

## Layout

From top to bottom:

1. **The Agents header,** unchanged: the agent and project pickers, Wall time | Tokens, and the tabs.
2. **The status line:** Runs All | Selected on the left. On the right, either "All 214 transcripts summarised" or a progress bar with "41 of 124 transcripts summarised" and the failed count.
3. **A split pane:** the tool table on the left and the detail pane on the right. The separator can be dragged.

The runs table under the heatmap is not shown on this tab, because the detail pane's list of outputs takes its place.

## Tool table

- The first row is **All tools**, then one row per tool. The list starts sorted by number of outputs, largest first, and any column header sorts by that column.
- Columns: Tool, Outputs, Size in characters, Median size, Referenced (a share bar and a percentage), Outcomes (a bar of the four outcomes), and By week (a sparkline with the definition changes marked).
- A tool with few outputs keeps its row at full contrast, and its count stays in plain view. The detail pane then states what the share comes from: "The share comes from 2 outputs and 85 new values."
- At 1280×800 the Median and By week columns are hidden. They come back as the pane is widened.
- Under the table, a legend and the fixed rule: "A new value is 4 or more characters that were not in the context yet. It counts as referenced when the agent writes it again later."

## Detail pane

For the selected tool, or for All tools:

1. **Header:** the tool name with a Text or JSON tag, the number of outputs, the total and median size, and "◇ 18% of new values referenced: 28,296 of 155,913".
2. **Outcome bar** with a count for each outcome.
3. **Referenced share by week,** with a dashed line at each definition change and each week's output count under the axis. A week with no outputs breaks the line.
4. **The list:**
   - For All tools, the largest outputs.
   - For a text tool, its outputs, newest first. Each row shows the run, the date and step, the size, "x of y" new values referenced, and the outcome.
   - For a JSON tool, two tabs, **Fields** and **Outputs**. Fields lists each field that holds at least one new value, with the number of outputs it appears in, its new values, how many were referenced and the share. Core stores no other fields, so a field whose values are all short, or were all in the context already, is not listed. The list is sorted by new values and filters by All, Referenced and No visible reference. Fields whose keys vary are merged into one path, such as `files.*.lines.pct` or `rows.*[]`, with a tag saying "keys are paths" or "keys are numbers".

**Open in Lifetime** opens the selected output's run on the Lifetime page, at the step where the output arrived, with the item selected.

## Outcomes

Each output has exactly one outcome. They are never merged.

| Outcome | Meaning | Look |
|---|---|---|
| Referenced, last at step N | At least one new value from the output was written again later | Filled blue |
| No visible reference | The output had new values, and none was written again | Blue outline |
| Nothing new to trace | Every value in the output was already in the context | Grey |
| Not known | The context before the output is not known: the run did not record the agent's prompt, or the output arrived after a step that was not recorded | Dashed amber |

## Values

- A value is a path, an ID, a number or a code name of 4 or more characters. The minimum is fixed and stated in the help text. Line numbers such as 41, small counts and plain words such as "else" are not values.
- An object key that is data counts as a value, by the same test that merges it into `*`. A coverage report keyed by file path, followed by an edit to that file, is a real reference. **This changes the rule in core** (`references.rs`) and needs a new summary version, so the app summarises every transcript again.
- A value is new if the context did not hold it yet. It counts as referenced when the agent writes it again in a later tool-call input or in its own output. The match is exact.
- The Lifetime page uses the same rule and the same unit, so one matcher in `micromanage-core` serves both. Both pages say "K of N values".

The words are "no visible reference", never "unused", "wasted", "ignored" or "bloated", because an agent can use something without quoting it. Nothing is scored or ranked, and nothing is red or green.

## Summarising

- Progress counts the transcripts of the projects in the picker. The view's numbers cover only finished transcripts, and a line says so: "These numbers cover 14 of 58 code-reviewer runs. The rest are not summarised yet."
- A transcript that cannot be read is named with its reason, under "Could not be read, so counted as done".
- A group with no tool calls shows "No tool outputs", with the number of runs.
- A group whose runs did not record the agent's prompt shows every outcome as not known. Sizes and counts are still exact, and the weekly chart shows output counts with a notice in place of the share.

## Selection

**Runs: All | Selected** narrows the view to the runs selected on the heatmap. When a selection narrows it, every count follows the selection.

## Keys

| Key | Action |
|---|---|
| J, K | Next or previous row in the focused list |
| Enter | On a tool: open it in the detail pane. On an output: open it in Lifetime. |
| Esc | Go back to All tools |
| Tab | Move between the tool table, the detail tabs and the list under them |
| [ ] | Switch between Fields and Outputs |

Every number opens its transcript lines, as on the other pages.

## Exact facts and hints

Counts of outputs, sizes, dates, steps and new values are exact, and drawn in black. The share, the referenced counts and the outcomes are hints, in blue with a ◇, as on the Lifetime page. Sizes are always characters. No output shows a token count.

## Widgets

- **Custom-painted:** the share bars, the outcome bars, the sparklines, the weekly share chart with its definition markers, the progress bar and the drag handle.
- **gpui-component:** the tables with their sorting, the tabs, the segmented buttons, the pickers, the resizable split pane and the tooltips.

## Decisions

1. **Unit:** values, on both pages. The Lifetime boards say "6 of 48 values" for the same coverage report.
2. **Progress count:** limited to the transcripts of the projects in the picker, as drawn. Settings still counts all 214 transcript files.
3. **Nav bar:** use Findings (`nav.findings`). The mockups still say Sign-off.
4. **Object keys:** counted as values when they are data, as described under Values.

## As built

The view was built in T-60. Where it differs from this file, the list is under "As built (T-60)" in [`../superpowers/specs/2026-12-23-lifetime-design.md`](../superpowers/specs/2026-12-23-lifetime-design.md).

## Sample data

All data is invented and comes from the same dataset as the other screens. code-reviewer's 90 runs, the hero run's tools and the coverage report (38,420 chars at step 3 of test-writer #1) match the Agents and Lifetime pages.
