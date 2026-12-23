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
| Handoff view: the brief, hovering a parent item | [brief](lifetime/11-handoff-brief.png), [dark](lifetime/11-handoff-brief.dark.png) |
| Handoff view: the follow-up | [follow-up](lifetime/11b-handoff-follow-up.png) |
| Handoff view: handback 1, the other way | [handback](lifetime/11c-handoff-handback.png) |
| A tool result opened, referenced fields marked | [tool result](lifetime/12-tool-result-opened.png) |
| A handback opened in the main agent | [handback opened](lifetime/12b-handback-opened.png) |
| Cache cut short, context compacted, not recorded, not finished | [cut](lifetime/13-cache-cut.png), [compacted](lifetime/13b-compacted.png), [not recorded](lifetime/13c-not-recorded.png), [not finished](lifetime/13d-not-finished.png) |

The images in rows 12 and 13 are drawn in the A layout. Their content carries over to B unchanged: an opened item's line pane and a state notice take the place of B's step card. In B, the cache cut and the compaction also appear in the Stacked bars, as the 400-step image shows.

## Layout

From top to bottom:

1. **Header:** the breadcrumb (Runs, the run, the parent agent, this agent), the agent's facts, the flag stepper (◂ Flag 7 of 11 ▸), Back and Show in timeline. Each ancestor in the breadcrumb is one click away.
2. **Context items panel,** with the Items | Stacked toggle. It fills the width except for the step card.
3. **Step card** on the right, for the selected step: the items new at this step, its calls, its handoff links, its token counts, and the Prompt and Output buttons.
4. **Flag bar** at the bottom, when a flag is selected. It is the same as the delegation inspector's.

## Items mode

Each context item is a row, and each step is a column. A step's column header shows its number, its calls, and a bar of how much of the prompt was read from the cache.

- **A bar starts** at the step where the item entered the context. This is exact. An agent's output from step 4 enters the context at step 5.
- **A bar ends** where the item left the context, which is a compaction, or else at the last step. This is exact, because Claude Code resends the whole context with every request until it compacts.
- **The bar is solid** up to the item's last visible reference and **pale** after it. ◇ marks each step with a visible reference. Both are hints (see below).

## Stacked mode

The same segments drop into their step's column and stack. Each segment's height is proportional to its size in characters, so a column's height is that step's context size, and the columns together show the context growing. The oldest item is at the bottom. Colours and the solid or pale split are the same as in Items.

- Each step's total in characters is shown above its bar. The cache reach is a black tick.
- The y-axis takes the place of the row labels.
- Switching modes moves every segment from its row to its stack in about half a second, so the person can see where each item went. Without the animation, the switch still works.
- Sizes are characters, never tokens per item. The prompt token counts in the step card are separate.

## Selecting

- **A step:** click its column header, or press J and K. The step card shows that step.
- **An item:** click its row in Items, or one of its segments in Stacked. The step moves to the step where the item arrived, so the step card lists it under New. Clicking the selected item again clears the selection and leaves the step where it is. If the step changes, any selected flag is cleared.
  - In Items, the item's row is highlighted.
  - In Stacked, its segment is outlined in every step, a ribbon joins its segments across steps, and the other items fade. A box where the row labels were gives its size, the steps it was in the context and its last visible reference.
- **Hovering a segment** shows the item, its size, when it arrived and its last visible reference.
- **Two items open a line pane** in place of the step card: a tool result and a handback. The pane marks the referenced lines or fields, and lists the later steps that referenced them.

## A long agent

Above 40 steps, Stacked groups the segments by kind, the same way the run breakdown's long charts do. The left column lists each kind's size at the selected step, including the part with no visible reference. Items mode should group the rows by kind, with each kind opening to its items. That grouping is not drawn yet.

## Handoff view

Every handoff opens the same view, with tabs for **Brief**, **Follow-up**, **Handback 1** and so on. The links that open it:

- in the child's step cards: "Brief from orchestrator step 5", "Follow-up from orchestrator step 14" and "Handback 1 to orchestrator step 7"
- in the parent's step cards: "Handback 1 from code-reviewer #1"

The sender's items, up to the step it sent from, are on the left. The receiver's whole lifetime is on the right, with the message's row marked. For the brief and the follow-up, the sender is the orchestrator. For a handback, the sender is the child. Under each side's title, a link opens that agent at the step involved.

- **A blue dashed line** joins a sender's item to the message when the message contains a value from that item. A value is a path, an identifier, a branch or a phrase. The match is exact, but that the message took the value from this item is a hint.
- **An orange line** joins a sender's item to a receiver's item when the receiver made the same call (the same tool and the same input) after the message arrived, and the sender had finished that call before sending. This is exact. Calls are counted until the next handoff arrives.
- **Hovering a blue line or a sender's row** dims the other lines and shows each shared value with:
  - where it sits in the sender's item: "in the call at step 1" or "line 58 of this item"
  - which line of the message has it
  - whether the receiver used it in its calls afterwards, and at which steps
- **Hovering an orange line** shows the call, the step on each side and the characters read again.
- **The right panel** shows the message text with every shared value underlined. Hovering a value lights up every item it came from. Under it, "Found again" lists the orange lines. Each one carries its delegation flag when a detector made one (Rediscovery, Repeated work), or "Same call" when no detector covers it.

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

Exact facts are solid and drawn in the item's kind colour: steps, sizes, arrival, compaction, tokens, cache reach and flags. A hint is blue, drawn with ◇ or a dashed line: the last visible reference, the solid or pale split, "N of M lines referenced", and "in the brief". The words are "no visible reference", never "unused", because an agent can use something without quoting it.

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

1. **What counts as a visible reference?** The design assumes exact text matching against later tool-call inputs and the agent's own output. The rule still needs to say how values are taken from an item: which paths, identifiers and quoted strings, and how short a value may be. It decides every hint on this page.
2. **Should rediscovery cover follow-ups?** The detector only counts calls a child repeats from before it was spawned. After the follow-up, code-reviewer re-reads `keys.ts`, which the orchestrator had read, and the view shows it as "Same call". If the detector is extended, the flag would appear there instead.
3. **The nav bar in these mockups still says Sign-off.** `main` has since renamed it Findings (`nav.findings`). The page should use the current nav.
4. **Items mode for long agents,** grouped by kind, is described above but not drawn.
5. **Handbacks are hard to tell from the system prompt by colour alone.** The palette check puts handback teal (`k-hbf`) against the system-prompt grey at ΔE 6.7 in light and 6.2 in dark, where 15 is the minimum for full colour vision. Next to tool-result teal, it is 4.1 and 3.9 for colour-blind readers. Items mode labels every row and hover names every Stacked segment, so nothing depends on colour alone. A stripe texture on handback segments would fix it, if the developer agrees.
6. **Screen 04 can be retired** once this page is in, because Lifetime shows everything it shows. Whether the existing delegation inspector stays as a shortcut is the developer's call.

## Sample data

All data is invented and comes from the same dataset as the other screens. The hero run's totals match the run breakdown. Where a value sits inside an item's content (for example "line 58") is sample data, because the mockups have no real file contents.
