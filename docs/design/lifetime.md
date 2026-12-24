# Lifetime page

The Lifetime page shows one agent's steps and its context at each step. It also takes over everything the delegation inspector (screen 04) shows: the brief, follow-ups, actions, handbacks, the three flags, stepping through flags, and the way back to the timeline. It answers `lifetime-brief.md` (23 December 2026).

The design is **version B, item lanes**. Version A ("steps and context") is still on the canvas's "Lifetime" page for comparison, but it is not part of this handoff. The canvas's "Lifetime, click-through" page has a clickable B board.

All texts are under `life:` in [`strings.yml`](strings.yml). The HTML copies in [`export/`](export/) start with `Life`.

## Images

All images are 1440×900.

| What | Image |
|---|---|
| Items mode, an item selected | [items](lifetime/10-lifetime-items.png), [dark](lifetime/10-lifetime-items.dark.png), [1280×800](lifetime/10-lifetime-items.1280x800.png) |
| Stacked mode, the same item, one segment hovered | [stacked](lifetime/10b-lifetime-stacked.png), [dark](lifetime/10b-lifetime-stacked.dark.png) |
| A 400-step agent, Stacked by kind | [400 steps](lifetime/10c-lifetime-400-steps.png) |
| A 400-step agent, Items sorted by size | [400 steps, items](lifetime/10d-lifetime-400-steps-items.png) |
| Handoff view: the brief, hovering a parent item | [brief](lifetime/11-handoff-brief.png), [dark](lifetime/11-handoff-brief.dark.png) |
| Handoff view: the follow-up | [follow-up](lifetime/11b-handoff-follow-up.png) |
| Handoff view: handback 1, the other way | [handback](lifetime/11c-handoff-handback.png) |
| Handoff view: a subagent spawned at step 150 of a 400-step parent, about 300 items | [long parent](lifetime/11d-handoff-long-parent.png) |
| A tool result opened, referenced fields marked | [tool result](lifetime/12-tool-result-opened.png) |
| An older run whose context was not recorded | [not recorded](lifetime/13c-not-recorded.png) |
| A handback opened in the main agent | [handback opened](lifetime/12b-handback-opened.png) |
| Cache cut short, context compacted, not finished | [cut](lifetime/13-cache-cut.png), [compacted](lifetime/13b-compacted.png), [not finished](lifetime/13d-not-finished.png) |

The last two rows are still drawn in the A layout. Their content carries over to B unchanged: an opened item's line pane and a state notice take the place of B's step card. In B, the cache cut and the compaction also appear in the Stacked bars, as the 400-step image shows.

## Layout

From top to bottom:

1. **Header:** the breadcrumb (Runs, the run, the parent agent, this agent), the agent's facts, the flag stepper (◂ Flag 7 of 11 ▸), Back and Show in timeline. Each ancestor in the breadcrumb is one click away.
2. **Context items panel,** with the Items | Stacked toggle. It fills the width except for the step card.
3. **Step card** on the right, for the selected step: the items new at this step, its calls, its handoff links, its token counts, and the Prompt and Output buttons.
4. **Flag bar** at the bottom, when a flag is selected. It carries what the delegation inspector's did: the flag's kind, the call, what the flag means, both calls and View both calls.

## Items mode

Each context item is a row, and each step is a column. A step's column header shows its number, its calls, and a bar of how much of the prompt was read from the cache.

A column is never narrower than 64 px. When the steps do not all fit, the columns scroll sideways and the names stay in place. [Above 40 steps](#a-long-agent) the columns become one axis instead.

A note, such as a reminder that Claude Code adds, is named by its own first line, without a leading `<system-reminder>`. The names in the images ("CLAUDE.md", "Git status") are sample data: nothing in a transcript gives them.

The rows can be sorted by **arrival** or by **size**, with the largest item first. Arrival is the default. Sorting by size brings a large item with a long pale bar to the top at any length. The rows move to their new places, as in the switch between modes. Stacked mode does not use the sort: it follows the order of the prompt.

- **A bar starts** at the step where the item entered the context. This is exact. An agent's output from step 4 enters the context at step 5.
- **A bar ends** where the recorded requests show the item leaving the context, or else at the last step. Usually that is a compaction, but a request can also drop or replace earlier messages without one. This is exact, because each recorded request lists what it sent.
- **The bar is solid** up to the item's last visible reference and **pale** after it. ◇ marks every step with a visible reference, not only the last. Both are hints (see below).
- **An item with nothing new to trace is solid without ◇.** Every value in it was already in the context, so nothing can be said about later references. The same goes for an item that may have been referenced at an earlier step that was not recorded. The tooltip says which it is.

## Stacked mode

The same segments drop into their step's column and stack. Each segment's height is proportional to its size in characters, so a column's height is that step's context size, and the columns together show the context growing. The items are in the order of the prompt, with its start at the bottom. This is the order of arrival, except where something early was replaced, such as the tool definitions. In this order the cached part is always one piece at the bottom, so the cache reach can be drawn as one tick. Colours and the solid or pale split are the same as in Items.

- A segment under 6 px high has no ◇, unless it is the selected item, because diamonds would cover the stack. Its tooltip still gives the last visible reference.
- Each step's total in characters is shown above its bar. The cache reach is a black tick.
- The y-axis takes the place of the row labels.
- Switching modes moves every segment from its row to its stack in about half a second, so the person can see where each item went. Without the animation, the switch still works.
- A step whose context was not recorded has a short dashed box and no total. When no step was recorded, Stacked is not available.
- Sizes are characters, never tokens per item. The prompt token counts in the step card are separate.

## Selecting

- **A step:** click its column header, or press J and K. The step card shows that step.
- **An item:** click its row in Items, or one of its segments in Stacked. The step moves to the step where the item arrived, so the step card lists it under New. Clicking the selected item again clears the selection and leaves the step where it is. If the step changes, any selected flag is cleared.
  - In Items, the item's row is highlighted.
  - In Stacked, its segment is outlined in every step, a ribbon joins its segments across steps, and the other items fade. A box where the row labels were gives its size, the steps it was in the context and its last visible reference.
- **Hovering a segment** shows the item, its size, when it arrived and its last visible reference.
- **Two items open a line pane** in place of the step card: a tool result and a handback. The pane marks the referenced lines or fields, and lists the later steps that referenced them.
  - Clicking the item only selects it. O opens it, and so does the Open button under "Selected item" in the step card.
  - The text opens just above the first marked line. JSON is shown indented, with one field per line.
  - "3 of 5 values referenced" counts the item's values that were new to the context, as the Tool outputs view does (T-60). It was a count of lines or fields before.
  - A step under "Referenced later" opens the line the agent wrote. Close goes back to the item.
  - A result that is only an image, or has no text, opens its transcript line instead.
  - When the transcript has changed since the page opened, the pane says so instead of marking text the references were not found in. A value that crosses the 2,000-character cut of a line is underlined up to the cut.

## A long agent

Long agents are the normal case: half of main agents run past 40 steps. Above 40 steps, both modes change form.

- **Items:**
  - The step columns become one continuous step axis. ▼ marks a cache cut and □ a compaction. When both are at the same step, they are side by side.
  - Ticks are every 10, 50, 100, 500 or 1,000 steps: the first of these that leaves 48 px between labels. A 400-step agent gets a tick every 50 steps.
  - A strip under the axis shows how much of each step's prompt was read from cache. The legend names it, because a label on the strip would hide the first steps.
  - Each item is one bar, solid up to its last visible reference and pale after it. Each visible reference is a thin blue tick instead of a ◇, because diamonds would overlap. Ticks closer than 4 px to the one before show only above and below the bar, so that the bar stays in view.
  - The selected step is an amber line through every row. Rows that are not in the context at that step are greyed.
  - The header gives the item count and how many are in the context at the selected step.
  - Sorting by size is the quick way to find the few large items. The image shows the first rows of 806.
- **Stacked:** the segments are grouped by kind, the same way the run breakdown's long charts do. The left column lists each kind's size at the selected step, and under it the part with no visible reference. The chart has the same plot area as Items, so the steps stay in place when the mode changes. Under it, a line names the step of a single cache cut or compaction, or counts them when there are more.
- **Switching modes** is instant above 40 steps. The two forms have no pieces in common, because Stacked groups by kind. Sorting still moves the rows.

## Handoff view

Every handoff opens the same view, with tabs for **Brief**, **Follow-up**, **Handback 1** and so on. The links that open it:

- in the child's step cards: "Brief from orchestrator step 5", "Follow-up from orchestrator step 14" and "Handback 1 to orchestrator step 7"
- in the parent's step cards: "Handback 1 from code-reviewer #1"

The sender's items, up to the step it sent from, are on the left. The receiver's whole lifetime is on the right, with the message's row marked. For the brief and the follow-up, the sender is the orchestrator. For a handback, the sender is the child. Under each side's title, a link opens that agent at the step involved.

- **A blue dashed line** joins a sender's item to the message when the message contains a value from that item. A value is a path, an identifier, a branch or a phrase. The match is exact, but that the message took the value from this item is a hint.
- **An orange line** joins a sender's item to a receiver's item when the receiver made the same call (the same tool and the same input) after the message arrived, and the sender had finished that call before sending. This is exact. Calls are counted until the next handoff arrives.
- **Hovering a sender's row** dims the other lines and shows each shared value with:
  - where it sits in the sender's item: "in the call at step 1" or "line 58 of this item"
  - which line of the message has it
  - whether the receiver used it in its calls afterwards, and at which steps
- **Hovering an entry under Found again** lights its orange line and both rows, and shows the call, the step on each side and the characters read again. The lines themselves are not hover targets, because they cross each other and a hover on one would be ambiguous.
- **The right panel** shows the message text with every shared value underlined. Hovering a value lights up every item it came from. Under it, "Found again" lists the orange lines. Each one carries its delegation flag when a detector made one (Rediscovery, Repeated work), or "Same call" when no detector covers it.
- **What counts as a value:** paths, IDs, numbers and code names, such as a function, a header or a branch. Plain phrases do not count, so the sample brief shares 4 values with the orchestrator's context.

### A sender with hundreds of items

Most subagents are spawned after the parent's step 40. The long-parent image shows a subagent spawned at step 150 of the 400-step orchestrator, which has 303 items in its context at that point.

- **The sender's side shows only linked items by default:** the items that share a value with the message, and those whose call the receiver made again. "Linked 14 | All 303" switches to every item. Between linked items, a gap row folds the rest, for example "104 other items, 171,889 chars", so their order stays visible.
- **Its steps run on a continuous axis,** as in a long Items view. The rows can be sorted by arrival or by size.
- **A value found in many items links only its two newest ones,** because a directory such as `src/routes/` can be in dozens. The tooltip says how many items have the value in all, and from which step. Under the message, "Shared values" lists each value with its item count.
- **A call the parent made many times links its newest result,** and says how many times the parent made it before the brief.

## Keys

| Key | Action |
|---|---|
| J, K | Next or previous step |
| [ ] | Previous or next flag |
| S | Switch between Items and Stacked |
| B | Open the brief in the handoff view |
| O | Open the selected item's line pane |
| Esc | Close the pane or the handoff view |
| Backspace | Go back through the agents and views visited, newest first. Changing step within one agent is not part of this history. |

Each agent keeps its own selected step and item.

## Exact facts and hints

Exact facts are solid and drawn in the item's kind colour: steps, sizes, arrival, compaction, tokens, cache reach and flags. A hint is blue, drawn with ◇ or a dashed line: the last visible reference, the solid or pale split, "K of N values referenced", and "in the brief". The words are "no visible reference", never "unused", because an agent can use something without quoting it.

The new colours are in [`tokens.md`](tokens.md), under Lifetime.

## Widgets

- **Custom-painted:**
  - the lanes plot. Each item is one element per step, with a row position and a stack position, so that the switch between modes can animate.
  - the ribbons, the handoff connectors, and the Stacked chart for long agents
- **gpui-component:**
  - the Items | Stacked toggle, the handoff tabs and the flag stepper (buttons and a segmented group)
  - the scroll areas
  - the tooltips. They need to hold several lines of mixed styles.
  - the step card's buttons

## Open questions

1. **How are values taken from an item?** Decided with the Tool outputs view: a value is a path, an ID, a number or a code name of 4 or more characters, including an object key that is data, such as a file path. It is matched exactly against later tool-call inputs and the agent's own output. A line number such as 41 does not count. Both pages use one matcher and say "K of N values". The rule is written out in `tool-outputs.md`, on the `design/tool-outputs` branch.
2. **Should rediscovery cover follow-ups?** The detector only counts calls a child repeats from before it was spawned. After the follow-up, code-reviewer re-reads `keys.ts`, which the orchestrator had read, and the view shows it as "Same call". If the detector is extended, the flag would appear there instead.
3. **The nav bar in these mockups still says Sign-off.** Decided: use Findings (`nav.findings`).
4. **Items leaving the context without a compaction.** Requests can drop or replace earlier messages: 14 requests across 10 transcripts do, while only 4 transcripts have a compaction. The bars should end where the recorded requests show an item leaving. The sample data has only compactions, so no board shows such an ending yet.
5. **Screen 04 is retired.** D-24 decided that Lifetime replaces the delegation inspector, and T-57 removed it.

## Sample data

All data is invented and comes from the same dataset as the other screens. The hero run's totals match the run breakdown. Where a value sits inside an item's content (for example "line 58") is sample data, because the mockups have no real file contents.
