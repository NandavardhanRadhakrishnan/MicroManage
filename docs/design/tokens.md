# Tokens

"Big Board" tokens come from the design system. "Added" tokens belong to MicroManage and are defined at the top of `export/mm.css`. The picture is [`screens/00-shared-parts.png`](screens/00-shared-parts.png).

## Time categories (added)

These are fixed. `ink-muted` is the one Big Board token.

| Category | Token | Light | Dark | Bar |
|---|---|---|---|---|
| Model | `fill-model` | `#dc4a2a` | `#ff5533` | Solid, 10 px tall, centred in the row |
| Tools | `fill-tool` | `#0b6b7d` | `#8fe0ec` | Solid, 18 px tall. 12 px in a tool row. |
| Waiting | `fill-wait` on `soft-wait` | `#c765be` | `#e47fdc` | 1 px outline, 18 px tall, 2 px stripes at 135° every 7 px |
| Other | `ink-muted` | `#57534c` | `#a69f94` | 1 px outline, 18 px tall, no fill, at least 4 px wide |

The split bar at the top of a run is 34 px tall. Bars in a table are 12 px tall. Text about a category uses the darker Big Board colour: `trace` for model, `trace-cyan` for tools, `trace-magenta` for waiting.

Model, tools and waiting were checked as a set for colour-blind separation. The closest pair scores ΔE 11.3 in light and 12.1 in dark, where 8 is the usual minimum.

## Meaning

| Token | Light | Dark | Used for |
|---|---|---|---|
| `fill-hl` | `#c67200` | `#ffb347` | Added. Selected cells, dots and bars, matched text, outline of unknown states |
| `soft-hl` | `#f4e3c4` | `#33260f` | Added. Selected row, background of unknown states |
| `readout` | `#874700` | `#ffb347` | Big Board. Amber text, focus ring |
| `trace` | `#b72d16` | `#ff5533` | Big Board. Main button, current tab, sign-off count |
| `label` | `#a3391b` | `#ff8a5c` | Big Board. Section headings, hovered number |

## Diff (added)

| Token | Light | Dark | Used for |
|---|---|---|---|
| `add-bg` | `#d9edd4` | `#10291a` | Added line |
| `add-text` | `#1a6330` | `#8fe3a5` | Text of an added line |
| `add-word` | `#a8d9a6` | `#1f5a35` | Added words inside a line |
| `del-bg` | `#f8dcd4` | `#351410` | Removed line |
| `del-text` | `#a3230f` | `#ff9c88` | Text of a removed line |
| `del-word` | `#f5c0b5` | `#6d2418` | Removed words inside a line |

The + and − signs stay, so the diff also reads without colour.

## Flags

| Flag | Text | Background | Light background | Dark background |
|---|---|---|---|---|
| Rediscovery | `readout` | `soft-hl` | `#f4e3c4` | `#33260f` |
| Sibling overlap | `trace-cyan` | `soft-tool` | `#d3e5e6` | `#12292d` |
| Repeated work | `trace-magenta` | `soft-wait` | `#f0dcec` | `#2f1a2d` |

## Transcript text

| Part | Token | Light | Dark |
|---|---|---|---|
| Key | `trace-cyan` | `#1c6a76` | `#a6e6ef` |
| String | `readout` | `#874700` | `#ffb347` |
| Number, true, false, null | `trace-magenta` | `#952b8d` | `#e47fdc` |
| Punctuation | `ink-muted` | `#57534c` | `#a69f94` |

## Surfaces and text

| Token | Light | Dark | Used for |
|---|---|---|---|
| `board` | `#f5f3ec` | `#0b0d0d` | Big Board. Panels, top and bottom bars |
| `ground` | `#e6e4dd` | `#050606` | Big Board. Window behind the panels, hovered row |
| `frame` | `#8f9692` | `#3a403e` | Big Board. Panel boxes, the line under a panel title |
| `rule` | `#dcd9cf` | `#212625` | Added. Table and grid lines inside a panel |
| `ink` | `#1b1d1c` | `#ece7dd` | Big Board. Text and numbers |
| `ink-muted` | `#57534c` | `#a69f94` | Big Board. Secondary text, unselected dots and bars |
| `on-trace` | `#ffffff` | `#0b0d0d` | Big Board. Text on the main button |

## Heatmap

| Cell | Fill |
|---|---|
| Empty | `ink` at 4% over `board` |
| 1 run | `ink` at 16% |
| 2 runs | `ink` at 30% |
| 3 or more | `ink` at 62% |
| Selected | `fill-hl` |

The count is printed in every cell that has runs. Before anything is selected, cells use the same steps in `fill-hl` instead of `ink`. That state is not drawn.

## Lifetime (added)

The kind of each context item on the Lifetime page. The pale form, used after an item's last visible reference, mixes the colour with `board`: 40% for `k-sys` and `k-tools`, 28 to 34% for the rest.

| Kind | Token | Light | Dark |
|---|---|---|---|
| System prompt | `k-sys` | `#a9a59a` | `#6b706d` |
| Tool definitions | `k-tools` | `#cbc7bb` | `#464b49` |
| Messages, brief, follow-up | `ink` | `#1b1d1c` | `#ece7dd` |
| Own output | `fill-model` | `#dc4a2a` | `#ff5533` |
| Tool results | `fill-tool` | `#0b6b7d` | `#8fe0ec` |
| Subagents started (an `Agent` result that only says the agent started) | `k-start` | `#8a3d9c` | `#c98ad8` |
| Handbacks | `k-hbf` | `#4f8a2e` | `#6fb04a` |
| Notes (CLAUDE.md, a changed file, a summary) | `ink-muted` outline | `#57534c` | `#a69f94` |

A hint, meaning a value seen again rather than an exact fact, has its own colour. It is used for nothing else.

| Token | Light | Dark | Used for |
|---|---|---|---|
| `hint` | `#2a5bd7` | `#8fb4ff` | Hint text, ◇ marks and long-view reference ticks, dashed handoff lines |
| `soft-hint` | `#e3eafb` | `#16223d` | Background of a highlighted shared value |

Own output, tool results and handbacks were checked as a set for colour-blind separation. The closest pair scores ΔE 12.5 in light and 21.3 in dark, where 8 is the usual minimum. Handbacks are green rather than striped, because stripes mean waiting. The system-prompt and tool-definition greys are background context and are not part of the set.

## Text styles

Every text uses one of these styles. No size is set anywhere else. The face is Big Board Mono in one weight (SIL Open Font License), in `export/ds/big-board/fonts/`.

| Token | Size / line | Used for |
|---|---|---|
| `text-hero` | 40 / 44 px | The one main number on a screen |
| `text-number` | 20 / 26 px | Category times, medians |
| `text-title` | 20 / 26 px | Screen title |
| `text-heading` | 14 / 21 px | Headings inside a panel, the query |
| `text-body` | 13 / 21 px | Reading text, names, large tables |
| `text-data` | 12 / 18 px | Tables, transcript text, section headings |
| `text-caption` | 11 / 15 px | Column heads, axis labels, tags |

Buttons, tabs and section headings are uppercase. `strings.yml` holds them in sentence case, and the style changes the case.

Durations are `MM:SS`, or `HH:MM:SS` from one hour. Numbers align right.

## Spacing

| Where | Value |
|---|---|
| Window side padding | 16 px |
| Between panels | 12 px |
| Panel box | 1 px, `frame` |
| Panel padding | 14 px |
| Panel title row | 36 px, with a 1 px line below it |
| Table cell sides | 10 px |
| Top bar, bottom bar | 44 px, 30 px |
| Timeline agent row, tool row | 30 px, 22 px |
| Timeline name column | 250 px, or 290 px for deep runs |
| Timeline indent | 16 px per level |
| Table row | 31 px, 37 px in large tables, 27 px in the token table |
| Corners | Square |
| Focus ring | 2 px, offset 2 px |

Every panel has a box. Only messages sit inside another box.
