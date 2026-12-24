# MicroManage UI design

These files answer the brief in [`design-requirements.md`](design-requirements.md). The editable version is the [MicroManage UI design canvas](https://claude.ai/artifact/E29jnZLv7t5RZba1AA2hR4), which is private to its owner until shared. The canvas also has a page named "Without boxes" with an alternative look, which is not part of this handoff. The look comes from the Big Board design system.

| File | Contents |
|---|---|
| [`strings.yml`](strings.yml) | Every text in the UI, by key |
| [`tokens.md`](tokens.md) | Colours, text styles, spacing |
| [`interactions.md`](interactions.md) | Navigation, selection, how a number opens its lines, shortcuts |
| [`widgets.md`](widgets.md) | Which parts use gpui-component and which are custom-painted |
| [`lifetime.md`](lifetime.md) | The Lifetime page: layout, modes, the handoff view, keys and open questions |
| [`export/`](export/) | HTML copies of every screen. Reference only, never shipped. |

## Changing a text

All 285 UI texts live in `strings.yml`. No screen holds a text of its own. The file uses the rust-i18n version 2 format, the same one gpui-component uses, so it can become the app's locale file without conversion.

- To find the key for a text, open any page in `export/` and add `?keys` to its address. Every text is replaced by its key.
- To preview a new wording, change it in `export/strings.js` and reload the page. Then make the same change in `strings.yml`, which is the source.
- `%{name}` marks a value that the app fills in. Keep the placeholders. The mockups keep them in their original order, but the app can move them.
- On the canvas, each screen has a "showKeys" setting that does the same as `?keys`.

Paths, commands, prompts, agent names and numbers are sample data, so they are not in the file. Search field names such as `agent_type` are part of the query language and are not translated.

## Screens

Every screen is 1440×900 with a light image and a `.dark.png`. Screens 02, 03 and 04 also have a `.1280x800.png`.

| Screen | Image | What to look at first | v1 goal |
|---|---|---|---|
| Awaiting sign-off | [01](screens/01-awaiting-sign-off.png) | The sessions to mark finished | Entry to goals 1 to 5 |
| Run breakdown | [02](screens/02-run-breakdown.png), [dark](screens/02-run-breakdown.dark.png), [per turn](screens/02b-run-breakdown-per-turn.png), [fitted to a call](screens/02c-run-breakdown-zoomed.png) | The time split bar | 1. Run breakdown |
| Agent history | [03](screens/03-agent-history.png), [dark](screens/03-agent-history.dark.png), [trend](screens/03b-agent-history-trend.png) | The selected runs | 2. History per agent type, and 3. "Why was this one different?" |
| Delegation inspector, replaced by the Lifetime page (D-24) and removed | [04](screens/04-delegation-inspector.png) | The flagged calls | 4. Delegation inspector, now on the Lifetime page |
| Before / after | [05](screens/05-before-after.png), [dark](screens/05-before-after.dark.png) | The two medians, then the diff | 5. Before/after by version |
| Search | [06](screens/06-search.png) | The query and the histogram | 6. Search across everything |
| Source view | [07](screens/07-source-view.png) | The number and its counted lines | 6, and the target of every number in goals 1 to 5 |
| Settings | [08](screens/08-settings.png) | | Supporting |
| Runs | [09](screens/09-runs.png) | The time bars | Entry to goal 1. Not in the brief, see decision 3. |
| Colour, text and shared parts | [00](screens/00-shared-parts.png) | | Reference for all screens |


## Lifetime

The Lifetime page, for one agent's steps and context, is described in [`lifetime.md`](lifetime.md), with its images in [`lifetime/`](lifetime/). It answers [`lifetime-brief.md`](lifetime-brief.md) and took over what the delegation inspector showed: the brief, follow-ups, actions, handbacks, the flags, stepping through them, View both calls and Show in timeline.

## Tool outputs

The Tool outputs view, a tab on the Agents page beside Heatmap and Trend, is described in [`tool-outputs.md`](tool-outputs.md), with its images in [`tool-outputs/`](tool-outputs/). It answers [`tool-outputs-brief.md`](tool-outputs-brief.md).

## States

| State | Image |
|---|---|
| Empty, showing the folder searched | [empty](states/empty.png) |
| Indexing in progress | [indexing](states/indexing.png) |
| Run marked "unparsed (version X)", with its reason | [unparsed-run](states/unparsed-run.png) |
| Run with "unknown version" | [unknown-version](states/unknown-version.png) |
| Subagent that hasn't finished | [unfinished-subagent](states/unfinished-subagent.png) |
| Session with no subagents | [no-subagents](states/no-subagents.png) |
| Very long run, 412 tool calls | [long-run](states/long-run.png) |
| Deeply nested subagents, six levels | [deep-nesting](states/deep-nesting.png) |

## Decisions

1. **Each screen has one thing to look at first.** It gets the largest type or the strongest colour. Details that used to share the screen are now behind a tab, a row click or "Show more". Each panel has a box, so the parts of a screen stay easy to tell apart.
2. **The definition diff uses standard red and green,** with the changed words marked inside each line. The developer asked for this on 2026-12-20. It shows which text was removed or added, not which version is better. Measured differences between runs stay uncoloured, because the app still never says that an agent improved.
3. **A Runs list was added.** The brief has no screen that lists signed-off runs, but unparsed runs need somewhere to appear and the run breakdown needs a way in.
4. **Time categories have fixed colours and shapes.** Model is red, tools teal, waiting hatched magenta and other an outline. The shapes keep them apart for colour-blind users.
5. **Amber means "selected".** On the heatmap, everything outside the selection turns grey. In before / after, amber marks the second version.
6. **A dashed amber outline means "the app does not know".** It marks unparsed runs, unknown versions and unfinished subagents. The bottom bar shows the unparsed and unknown-version counts on every screen.
7. **Each delegation flag has its own colour,** and each tag also carries its name.
8. **Numbers look plain until you point at their row.** Underlining every number all the time made the tables hard to read. Large numbers keep their underline.
9. **Only buttons, tabs and section headings are uppercase.** Big Board sets everything in uppercase, which made dense screens harder to scan and changed case-sensitive data.
10. **Some Big Board parts were left out.** There is no GO / NO GO prompt and no "OPR ERR" message, because the brief rules out a persona.
11. **Heatmap cells are square.**
12. **The timeline can fit the selection or the whole run.** Each button shows only when it would change the view.
13. **Some colours were added to Big Board.** The system has no diff green and no soft backgrounds, and its light theme needed brighter chart colours. [`tokens.md`](tokens.md) lists them.

## Open questions

1. **Uncommitted definition edits can be labelled with the wrong version.** The spec matches a run to a commit by time. If someone edits `code-reviewer.md` and runs it before committing, the run matches the previous commit and looks known. Either detect this or say on screen that versions are matched by commit time.
2. **Which category is an orchestrator waiting for a background subagent?** The spec lists waiting on the user, the coordinator or a permission prompt. The design shows this fourth case as "Waiting on subagent".
3. **Should a foreground `Agent` call count as tool time?** The spec's definition says yes, so the parent shows a long tool bar while its child works. See the 66% in [deep-nesting](states/deep-nesting.png).
4. **Do transcripts give a separate thinking token count?** The design treats thinking as part of output, so it is not added to the total again.
5. **`(` and `[` look almost the same in Big Board Mono at 12 px.** `rateLimit\(` can be read as `rateLimit\[`. The font needs rounder parentheses, or quoted text needs another monospace face.
6. **Where do the attribute buckets come from?** "Over 4,000 chars" and "over 12 Read calls" need a fixed rule, such as quartiles of all runs, so that the same data always gives the same buckets.
7. **Is the index written one file at a time?** The indexing screen has a Stop button, which is only useful if files already read are kept.
8. **Should dragging along the time axis zoom into that range, and should clicking one heatmap cell select its runs?** Neither is part of the design yet. A heatmap selection is made by dragging, and clicking a cell opens the runs behind it.

## Sample data

All data is invented. The runs, totals, medians, flags and selection counts come from one dataset, so they agree between screens. The prices in the price table are sample values, not quoted prices. The run list, sign-off list and search counts are illustrative.
