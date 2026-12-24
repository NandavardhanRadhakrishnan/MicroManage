# Interactions

## Navigation

```mermaid
flowchart TD
  F[Findings] -->|Finding| V[Source view]
  R[Runs] -->|Open run| B[Run breakdown]
  R -->|Unparsed tag| U[Unparsed reason]
  B -->|Agent name| L[Lifetime]
  L -->|Show in timeline| B
  V -->|Open the flagged call, on a flag occurrence| L
  A[Agents] -->|Open run| B
  A -->|Definition version| C[Before / after]
  C -->|Dot| B
  Q[Search] -->|Open run| B
  B & L & A & C & Q & F -->|Any number| V[Source view]
  V -->|Back or Esc| P[Previous screen, selection kept]
```

The six tabs are always visible: Findings, Runs, Agents, Before / after, Search, Settings. The Lifetime page and the source view keep the tab they were opened from. Show in timeline, on the Lifetime page, selects that agent. When its run is already open, it goes back to that run and keeps the zoom.

## A number opens its transcript lines

There is one affordance, used on every screen.

| State | Appearance |
|---|---|
| At rest | Plain. The largest numbers on a screen keep a dotted underline. |
| Row hovered | Every number in the row gets a dotted underline |
| Number hovered | Filled with `label`, text in `board`. A tooltip gives the line count. |
| Keyboard focus | 2 px focus ring and a dotted underline |
| No lines behind it | Never underlined |

1. Click the number, or focus it and press Enter.
2. The source view opens with the number and its parts on the left and the transcript on the right.
3. The lines that were counted are highlighted, and the value is marked inside each line. Other lines are grey.
4. Lines that repeat a message say "same message" and are not added.
5. Back or Esc returns to the previous screen with its scroll position and selection unchanged.
6. Click a line, or press Enter, to open it in the [line detail pane](#line-detail-pane).

Numbers that combine several files, such as a median over 35 runs, list one row per run on the left. Selecting a row shows that run's lines on the right.

Bars, heatmap cells, histogram bars and dots behave the same way. A click opens the lines or runs behind them.

## What is hidden, and how to reach it

| Screen | Behind a click |
|---|---|
| Run breakdown | Tool rows open with the triangle. Tokens per turn is the second tab, for the agent selected in the timeline. |
| Run breakdown | Details of a selected bar open in the [detail pane](#line-detail-pane) on the right |
| Agent history | Trend is the second tab. The four most different attributes show first, then "Show 5 more". The panel on the right is always there: with nothing selected it says how to select and shows the quartile cut points (D-7), so the charts never change size. |
| Before / after | Choose a project, group, file and two commits with runs. Agent files filter a mixed group to that definition. CLAUDE.md includes the entire scoped group. The latest two commits are selected initially. Opening a version from Agents pairs it with its predecessor or, for the earliest version, its successor. Time and tool calls are tabs beside tokens. “Show runs” lists unknown versions separately. Select a dot or an unknown run to open the run breakdown. |
| Search | Fields other than the first three start closed |

## Selection

| Where | Action | Result |
|---|---|---|
| Sign-off table | Click a row | Shows its subagents and last lines on the right |
| Sign-off table | Space, or click the box | Adds the session to the set for "Mark finished" |
| Timeline | Click a bar | Outlines the call and opens the detail pane |
| Timeline | Enter | Opens the detail pane on the selected bar |
| Timeline | Click a triangle | Shows or hides the agent's tool rows |
| Timeline | Click empty space in an agent's row | Selects the agent |
| Timeline | Click empty space below the rows, or Esc | Clears the selection. The zoom stays as it is. When the detail pane is open, Esc closes it first. |
| Timeline overview | Drag the box or its edges | Moves or resizes the visible range |
| Heatmap, trend | Drag | Selects runs. Everything else turns grey, and the panel on the right opens. |
| Heatmap, trend | Shift+drag | Adds to the selection |
| Heatmap, trend | Esc, or Clear | Clears the selection and any listed runs |
| Heatmap, trend | Click a cell or a dot | Lists the runs behind it in the table, with "Show all runs" above it |
| Agent history panel | Click a count | Lists the runs behind that count in the table |
| Agent history header | Click the unknown-version tag | Lists those runs in the table |
| Agent history table | Double-click a row, or Enter | Opens the run breakdown with that agent selected |
| Delegation flags | Click a flag | Explains it in the bottom bar. "View both calls" opens the two sets of lines side by side. |
| Flag counts above the actions | Click | Shows or hides that kind of flag. The calls stay. |
| Search fields | Click a value | Adds `field:value` to the query. Alt+click adds `NOT field:value`. |
| Search histogram | Drag | Narrows the time range |
| Table headers | Click | Sorts. A triangle marks the sorted column. |

A selection is shared by the heatmap, the trend and the runs table, and it stays when the metric changes. A new selection ends any list of runs, which may have been made from the old one. Changing the agent or the project clears both.

## Lifetime page

[`lifetime.md`](lifetime.md) describes the whole page. This is what works now.

| Action | Result |
|---|---|
| Click a step's header, or J, K | Selects the step. The step card shows it, and the columns scroll to it. When the rows are in order of arrival and no item is selected, J and K also scroll them to the first item new at that step. |
| Click the step axis, above 40 steps | Selects the step at that point. In Stacked, a click in the chart does the same. |
| Items, Stacked, or S | Switches between rows and stacks. The rows come back as they were left. If another step was chosen in Stacked and no item is selected, rows in order of arrival move to the first item new at that step. It does nothing for a run with no recorded context. |
| Hover a part of a stack | Shows the item, its size, the step where it arrived and its last visible reference. Up to 40 steps only. |
| Click a part of a stack | Selects the item, like a click on its row. Up to 40 steps only. |
| Click an item, in its row or under New | Selects the item and moves to the step where it arrived. Clicking it again clears it. |
| O, or Open under Selected item | Opens the selected item in place of the step card. A tool result or a handback opens as text, with its referenced lines or fields marked and the later steps listed. Any other item opens its first line, and so does every item of a run with no recorded context. |
| Click a step under Referenced later | Opens the transcript line the agent wrote. Close or Esc goes back to the item. |
| Hover ◇ with a number of steps, in an opened item | Lists the steps |
| Hover "Blue ◇ is a hint" | Says what a hint is |
| Click a call in the step card | Opens the call in place of the step card |
| Prompt | Lists every item of the step's request, in order. A click opens the item as O does. |
| Output | Shows the step's text, its lines and its calls |
| Arrival, Size | Sorts the rows. The selected item stays in view. With no item selected, Size starts at the largest item and Arrival at the first item new at the step. |
| Scroll | Moves through the items |
| Shift+scroll, or scroll sideways | Moves through the steps when they do not all fit |
| Esc, or Close | Closes the handoff view or what is in the step card's place. A second Esc clears the item, a third goes back. |
| Backspace | Goes back one page |
| Click a link under Handoff in the step card, or B | Opens the handoff view in place of the items and the step card. B opens the brief: the agent's own when it is a subagent, or its first child's. |
| Brief, Follow-up, Handback 1 | Switches the message. Each opens with the sender's items and the receiver's whole lifetime. |
| Hover a sender's row | Lights its lines and dims the others. The tooltip lists each shared value, where it is in the item and in the message, and the receiver's steps that used it. |
| Hover a value, in the message or under Shared values | Lights the sender's items that hold it |
| Hover an entry under Found again | Lights the call on both sides. The tooltip gives each side's step and the characters read again. |
| Linked, All | Above 40 sender steps only. Linked shows the items with a line and folds the rest into gap rows. All shows every item. |
| Open <agent> at step N | Opens that agent's Lifetime page at the step |
| ◂ Flag N of M ▸ in the header, or [ and ] | Selects the previous or next flag and moves to the step that made the agent's call. With no flag selected, the stepper says how many there are, and ] starts at the first. |
| A flag beside a call in the step card | Selects that flag |
| View both calls, in the flag bar | Opens the flag's two calls one above the other, the earlier on top. Close or Esc goes back to the step card. |
| Open the flagged call, in a finding's "Why this was flagged" | Opens the flagged agent's Lifetime page at the flag |

- A selected flag shows the flag bar under the items: its kind, the flagged call, what the flag means, both calls with their agents and times, and View both calls. It closes when the step changes, and with Esc after the item is cleared.
- The flags on a page are those with a call made at one of its steps, and those with the call that spawned the agent, which are at step 1.
- When the step changes, Prompt and Output follow it. An opened item or call closes, and so does Prompt when the new step's prompt was not recorded.
- Each agent keeps its step and item while the app is open. An agent opens at step 1 the first time.

## Line detail pane

Wherever a transcript line is shown clipped, starting with the source view, the whole line can be opened on the right. [`widgets.md`](widgets.md#line-detail-pane) lists what it shows.

| Action | Result |
|---|---|
| Click a line | Selects it and opens the pane |
| Enter | Opens the selected line, or the first line when none is selected |
| J, K | Selects the next or previous line. An open pane follows. |
| Next match | Selects the next counted line. An open pane follows. |
| Click a line under "Same message" | Opens it in the pane and selects it in the list |
| Parsed, Raw JSON | Switches the tab. The tab stays when another line opens. |
| Esc, or Close | Closes the pane. The selection stays. A second Esc goes back. |

On the run breakdown the same pane opens on a bar of the timeline: a call, calls drawn as one bar, or a segment of an agent's row, when it is clicked or when Enter is pressed on the selected one.

| Action | Result |
|---|---|
| Click a bar, or Enter | Opens the pane on the bar. Clicking another bar shows that one. |
| Click a line in the pane | Opens that line's detail inside the pane |
| Back | Returns from the line to the bar |
| Open lines | Opens the bar's lines in the source view. Back returns with the pane as it was. |
| Select an agent, or click below the rows | Closes the pane |
| Esc, or Close | Closes the pane. The selection stays. A second Esc clears it, a third goes back. |

## Resizing panes

| Action | Result |
|---|---|
| Hover a separator | The resize cursor shows and a short bar marks the separator |
| Drag a separator | Moves it. Neither pane gets smaller than its minimum. |
| Double-click a separator | Puts back the default size |

Sizes are kept per screen in the settings file, saved when the drag ends, so they are the same the next time the app opens. [`widgets.md`](widgets.md#resizable-panes) lists every separator with its default and minimums.

## Zooming the timeline

The controls sit at the right end of the timeline's title row. See [02](screens/02-run-breakdown.png) for the whole run and [02c](screens/02c-run-breakdown-zoomed.png) for the same run fitted to a selected call.

| Control | Shortcut | Result |
|---|---|---|
| Fit selection | F, or double-click a bar or the empty space in an agent's row | Fits the timeline to the selected call, wait or agent |
| Fit run | 0 | Shows the whole run again |
| + and − | + and − | Zooms by 1.5 times. The selection stays in place if it is visible, otherwise the centre does. |
| | Ctrl+scroll, or pinch | Zooms around the pointer |
| | Shift+scroll, or scroll sideways | Pans through time |
| | Scroll | Moves through the agents when they do not all fit |

- "Fit selection" shows only when something is selected and the view is not already fitted to it. "Fit run" shows only when the timeline is zoomed in. − is disabled when the whole run is visible.
- Fitting a call or a wait leaves at least a third of its length free on each side, so the neighbouring work stays visible. Fitting an agent covers its first to its last event, with 5% free on each side.
- The fitted view then grows outwards to whole axis steps, and it never goes past the start or end of the run. The shortest view is 5 s.
- Fitting also scrolls the selected row into view. It does not open or close any agent.
- Zooming changes only the timeline. The time split, the tokens and every duration still describe the whole run.
- A run opens showing the whole run. The zoom is kept when the user opens a number's lines and comes back.

## Flags

A flag is an exact match on tool and target. Each flag links to both calls.

| Flag | Rule used in the mockup |
|---|---|
| Rediscovery | The parent finished the same call before it spawned the child |
| Sibling overlap | Another child of the same parent used the same target |
| Repeated work | The parent made the same call after the child's handback |

Repeated work also covers spawning the same agent type again for the same work. That case is not drawn.

## Shortcuts

Use Cmd in place of Ctrl on macOS. The shortcuts panel behind "?" is not drawn.

| Key | Action | Where |
|---|---|---|
| Ctrl+1 to Ctrl+6 | Open a tab | Everywhere |
| Ctrl+K | Find a run, agent or session | Everywhere |
| Enter | Open the lines behind the focused number or row | Everywhere |
| Esc | Back, close the line detail pane, or clear the selection | Everywhere |
| ? | Show the shortcuts for this screen | Everywhere |
| J, K | Next, previous row | Tables, search results, source view lines |
| J, K | Next, previous call by start time across agents | Timeline |
| J, K | Next, previous step | Lifetime |
| O | Open the selected item | Lifetime |
| S | Switch between Items and Stacked | Lifetime |
| B | Open the brief in the handoff view | Lifetime |
| Backspace | Back one page, without closing a pane first | Any page opened from another |
| Space | Select, or expand | Sign-off, search |
| F, O | Mark finished, open anyway | Sign-off |
| Left, Right | Collapse, expand an agent | Timeline |
| F | Fit the selection | Timeline |
| +, −, 0 | Zoom in, zoom out, fit the run | Timeline |
| [, ] | Previous, next flag | Lifetime |
| / | Edit the query | Search |
| N, P | Next, previous match | Source view |
| C | Copy path and lines | Source view |

Single-letter keys do nothing while a text field has focus.

## At 1280×800

Side columns get narrower, and any panel that no longer fits scrolls on its own. No column is dropped, and the unparsed and unknown-version counts stay visible.
