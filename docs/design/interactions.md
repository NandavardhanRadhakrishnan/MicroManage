# Interactions

## Navigation

```mermaid
flowchart TD
  S[01 Sign-off] -->|Mark finished| R[02 Runs]
  S -->|Open anyway| B[Run breakdown]
  R -->|Open run| B
  R -->|Unparsed tag| U[Unparsed reason]
  B -->|Subagent name| D[Delegation inspector]
  D -->|Show in waterfall| B
  B -->|Compare| C[04 Before / after]
  A[03 Agents] -->|Open run| B
  A -->|Definition version| C
  C -->|Run dot or row| B
  Q[05 Search] -->|Open run| B
  B & D & A & C & Q & S -->|Any number| V[Source view]
  V -->|Esc| P[Previous screen, selection kept]
```

The six tabs are always visible: Sign-off, Runs, Agents, Before / after, Search, Settings. The delegation inspector belongs to Runs. The source view keeps the tab of the screen it was opened from.

The path above a screen title, such as "Runs / Review the rate-limit…", is clickable at each step.

## A number opens its transcript lines

There is one affordance, used on every screen.

| State | Appearance |
|---|---|
| At rest | 1 px dotted underline in `label` |
| Hover | Filled with `label`, text in `board`. A tooltip gives the line count, for example "8 lines in 1 file". |
| Keyboard focus | 2 px focus ring |
| No lines behind it | No underline |

1. Click the number, or focus it and press Enter.
2. The source view opens with the calculation on the left and the transcript on the right.
3. The lines that were counted are highlighted, and the value is marked inside each line.
4. Lines that were read but not added say why. For example, "same id, not added" marks the repeated `usage` on later lines with the same `message.id`.
5. Esc returns to the previous screen with its scroll position and selection unchanged.

Numbers that combine several files, such as a median over 35 runs, list one row per run on the left. Selecting a row shows that run's lines on the right.

Bars, heatmap cells, histogram bars and trend points behave the same way: a click opens the lines or runs behind them.

## Selection

| Where | Action | Result |
|---|---|---|
| Sign-off table | Click a row | Shows its subagents and last lines below |
| Sign-off table | Space, or click the box | Adds the session to the set for "Mark finished" |
| Waterfall | Click a bar | Fills "Selected call". The same call is outlined in the agent row and the tool row. |
| Waterfall | Click a triangle | Shows or hides the agent's tool rows |
| Waterfall | Scroll, Ctrl+scroll | Pans, zooms around the pointer |
| Waterfall overview (long runs) | Drag the box or its handles | Moves or resizes the visible range |
| Heatmap | Drag | Selects whole cells. The "In selection vs rest" panel opens. |
| Heatmap | Shift+drag | Adds to the selection |
| Heatmap | Esc, or Clear | Clears the selection and closes the panel |
| In selection vs rest | Click a count | Lists the runs behind that count |
| Delegation flags | Click a flag | Shows both calls below. "View both calls" opens the two sets of lines side by side. |
| Delegation flag filters | Toggle a box | Shows or hides that kind of flag. The calls stay. |
| Search fields | Click a value | Adds `field:value` to the query. Alt+click adds `NOT field:value`. |
| Search histogram | Drag | Narrows the time range |
| Table headers | Click | Sorts. A triangle marks the sorted column. |

A heatmap selection also marks the same runs in the trend chart and the runs table. The selection stays when the metric changes between duration and tokens.

## Flags

A flag is an exact match on tool and target. Each flag links to both calls.

| Flag | Rule used in the mockup |
|---|---|
| Rediscovery | The parent finished the same call before it spawned the child |
| Sibling overlap | Another child of the same parent used the same target |
| Repeated work | The parent made the same call after the child's handback |

Repeated work also covers spawning the same agent type again for the same work. That case is not drawn.

## Shortcuts

Use Cmd in place of Ctrl on macOS.

| Key | Action | Where |
|---|---|---|
| Ctrl+1 to Ctrl+6 | Open a tab | Everywhere |
| Ctrl+K | Find a run, agent or session | Everywhere |
| Enter | Open the lines behind the focused number or row | Everywhere |
| Esc | Back, or clear the selection | Everywhere |
| ? | Show the shortcuts for this screen | Everywhere |
| J, K | Next, previous row | Tables, calls, search results |
| Space | Select, or expand | Sign-off, search |
| F, O | Mark finished, open anyway | Sign-off |
| Left, Right | Collapse, expand an agent | Waterfall |
| +, −, 0 | Zoom in, zoom out, fit | Waterfall |
| [, ] | Previous, next flag | Delegation inspector |
| / | Edit the query | Search |
| N, P | Next, previous match | Source view |
| W, C | Wrap lines, copy path and lines | Source view |

Single-letter keys do nothing while a text field has focus.

## At 1280×800

- Side panels get narrower, and every panel that no longer fits scrolls on its own.
- The agent history table keeps its column widths and scrolls sideways. Started stays fixed on the left.
- The Runs table drops the Branch column.
- The status bar drops "Last scan". The unparsed and unknown-version counts always stay.
