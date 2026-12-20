# Tokens

Names and values come from the Big Board design system. The picture is [`screens/00-shared-parts.png`](screens/00-shared-parts.png).

## Time categories

These are fixed. No other mark on a run uses `trace-magenta`.

| Category | Token | Light | Dark | Bar |
|---|---|---|---|---|
| Model | `trace` | `#b72d16` | `#ff5533` | Solid, 8 px tall, centred in the row |
| Tools | `trace-white` | `#232524` | `#ece7dd` | Solid, 14 px tall. 10 px in a tool row. |
| Waiting | `trace-magenta` | `#952b8d` | `#e47fdc` | 1 px outline, 14 px tall, 1.5 px stripes at 135° every 6 px |
| Other | `ink-muted` | `#57534c` | `#a69f94` | 1 px outline, 14 px tall, no fill, at least 4 px wide |

In the split strip all four are 22 px tall. In a table cell they are 9 px tall.

Model, tools and waiting were checked as a set for colour-blind separation. The closest pair scores ΔE 17.6 in light and 20.7 in dark, where 8 is the usual minimum.

## Colours

| Token | Light | Dark | Used for |
|---|---|---|---|
| `ground` | `#e6e4dd` | `#050606` | Window behind the panels |
| `board` | `#f5f3ec` | `#0b0d0d` | Panels, tables, charts |
| `panel` | `#d3d6d1` | `#161a19` | Selected and hovered rows, added diff lines, agent rows at 55% over `board` |
| `frame` | `#8f9692` | `#3a403e` | Panel outlines, row rules. Decorative. |
| `grid` | `#e7c1b6` | `#5c1a10` | Chart grid. Decorative. |
| `grid-major` | `#c97a64` | `#a32e1b` | Axis lines, rule under table headers |
| `ink` | `#1b1d1c` | `#ece7dd` | Text, numbers, chart marks |
| `ink-muted` | `#57534c` | `#a69f94` | Field names, notes, the "rest" group |
| `label` | `#a3391b` | `#ff8a5c` | Titles, column heads, axis labels, number underlines |
| `readout` | `#874700` | `#ffb347` | The highlight: selection and difference. Also the focus ring. |
| `trace-cyan` | `#1c6a76` | `#a6e6ef` | Text quoted from a transcript |
| `trace` | `#b72d16` | `#ff5533` | Main button, current tab, checked boxes |
| `on-trace` | `#ffffff` | `#0b0d0d` | Text on the main button |
| `ink-disabled` | `#9a958c` | `#5d5850` | Disabled controls |

Text contrast is at least 4.5:1 for every text token on `board`, `panel` and `ground`, with one exception: `trace-cyan` on `panel` in light is 4.2:1, so highlighted transcript lines use `ink`.

## Heatmap ramp

The ramp mixes `ink` over `board`. The count is printed in every cell.

| Runs in cell | Mix | Light | Dark | Count colour |
|---|---|---|---|---|
| 0 | none | `#f5f3ec` | `#0b0d0d` | no text |
| 1 | 18% | `#ceccc7` | `#343432` | `ink` |
| 2 | 36% | `#a7a6a1` | `#5c5b58` | `ink` |
| 3 | 72% | `#585956` | `#adaaa3` | `board` |
| 4 or more | 100% | `#1b1d1c` | `#ece7dd` | `board` |

With a larger dataset, scale the steps to the highest count and print the new ranges in the legend.

## Type

There is one typeface, Big Board Mono (SIL Open Font License), in one weight. The font file is in `export/ds/big-board/fonts/`.

| Style | Size / line | Case |
|---|---|---|
| Screen title | 14 / 20 px | As written |
| Panel title | 12 / 16 px, +0.06 em | Uppercase |
| Split readout | 14 / 16 px | Digits |
| Field names and buttons | 11 to 12 / 16 px | Uppercase |
| Table text | 11 / 16 px | Data as written, labels uppercase |
| Axis label | 11 / 14 px | Uppercase |
| Quoted transcript text | 12 / 18 px | As written |

Durations are always `HH:MM:SS`, or `MM:SS` in narrow columns. Numbers align right.

## Spacing and shape

| Token | Value | Used for |
|---|---|---|
| `space-1` | 4 px | Between stacked labels |
| `space-2` | 8 px | Between panels, table cell sides |
| `space-3` | 12 px | Panel padding |
| `space-4` | 16 px | Window side padding |
| `space-6` | 24 px | Between navigation tabs |
| `radius-0` | 0 | Every corner |

| Fixed size | Value |
|---|---|
| Navigation bar | 40 px |
| Context bar | 50 px |
| Panel header | 30 px |
| Waterfall row | 18 px |
| Waterfall name column | 328 px, or 360 px for deep or long runs |
| Waterfall indent | 14 px per level |
| Table row | 23 px |
| Status bar | 24 px |
| Panel outline | 0.75 px |
| Focus ring | 2 px, offset 2 px |
