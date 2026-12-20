# MicroManage UI design

These files answer the brief in [`design-requirements.md`](design-requirements.md). The editable version is the [MicroManage UI design canvas](https://claude.ai/artifact/E29jnZLv7t5RZba1AA2hR4), which is private to its owner until shared. The look comes from the Big Board design system.

| File | Contents |
|---|---|
| [`tokens.md`](tokens.md) | Colours, time-category colours, type, spacing, radii |
| [`interactions.md`](interactions.md) | Navigation, selection, how a number opens its lines, shortcuts |
| [`widgets.md`](widgets.md) | Which parts use gpui-component and which are custom-painted |
| [`export/`](export/) | Static HTML copies of every screen. Reference only, never shipped. Open any `.html` file in a browser. |

## Screens

Every screen is 1440×900. Each one has a light image and a `.dark.png`. Screens 02, 03 and 04 also have a `.1280x800.png`.

| Screen | Image | v1 goal |
|---|---|---|
| Awaiting sign-off | [01](screens/01-awaiting-sign-off.png) | Entry to goals 1 to 5 |
| Run breakdown | [02](screens/02-run-breakdown.png), [dark](screens/02-run-breakdown.dark.png) | 1. Run breakdown |
| Agent history | [03](screens/03-agent-history.png), [dark](screens/03-agent-history.dark.png) | 2. History per agent type, and 3. "Why was this one different?" |
| Delegation inspector | [04](screens/04-delegation-inspector.png) | 4. Delegation inspector |
| Before / after | [05](screens/05-before-after.png) | 5. Before/after by version |
| Search | [06](screens/06-search.png) | 6. Search across everything |
| Source view | [07](screens/07-source-view.png) | 6, and the target of every number in goals 1 to 5 |
| Settings | [08](screens/08-settings.png) | Supporting |
| Runs | [09](screens/09-runs.png) | Entry to goal 1. Not in the brief, see decision 1. |
| Colour, type and shared parts | [00](screens/00-shared-parts.png) | Reference for all screens |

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

1. **A Runs list was added.** The brief has no screen that lists signed-off runs, but unparsed runs need somewhere to appear and the run breakdown needs a way in.
2. **Six numbered tabs are the whole navigation.** The numbers match Ctrl+1 to Ctrl+6. The delegation inspector and source view are reached by drilling down, so they have no tab.
3. **Time categories use shape as well as colour.** Model is a thin solid bar, tools a tall solid bar, waiting is hatched, other is an outline. The design system's first two trace colours, red and amber, are almost the same colour in the light theme, so amber is not used for a category.
4. **Waiting is hatched and labelled on the bar.** The hatch reads as "nothing running" at any length, and the label says who the agent waited for. Each agent row also prints its waiting share.
5. **Dashed outline always means "the app does not know".** It marks unparsed runs, unknown versions and unfinished subagents, and nothing else. The status bar shows the unparsed and unknown-version counts on every screen.
6. **Teal (cyan in dark) always means text quoted from a transcript.** Anything in another colour was written by the app.
7. **One highlight colour covers selection and difference.** It is amber-brown in light and amber in dark. The definition diff uses it with + and − signs, not green and red.
8. **Labels are uppercase and data keeps its case.** Big Board sets all text in uppercase, but paths, commands, commit hashes and model names are case-sensitive, so they are shown exactly as written.
9. **Themed Big Board parts were left out.** The brief rules out a persona, so there is no GO / NO GO prompt, no "OPR ERR" message and no status lamps.
10. **The heatmap uses grey, not a category colour,** and prints the count in each cell.
11. **"In selection vs rest" is ordered by the gap in share** and lists only attributes with a larger share in the selection. It shows counts and no verdict.
12. **Panels are 8 px apart.** Big Board suggests 32 px, which is too loose for this density.

## Open questions

1. **Uncommitted definition edits can be labelled with the wrong version.** The spec matches a run to a commit by time. If someone edits `code-reviewer.md` and runs it before committing, the run matches the previous commit and looks known. Either detect this or say on screen that versions are matched by commit time.
2. **Which category is an orchestrator waiting for a background subagent?** The spec lists waiting on the user, the coordinator or a permission prompt. The design shows this fourth case as "waiting on subagent".
3. **Should a foreground `Agent` call count as tool time?** The spec's definition says yes, so the parent shows a long tool bar while its child works. See the 61.9% in [deep-nesting](states/deep-nesting.png).
4. **Do transcripts give a separate thinking token count?** The design shows thinking as a part of output, so it is not added to the total again.
5. **`(` and `[` look almost the same in Big Board Mono at 11 to 12 px.** `rateLimit\(` can be read as `rateLimit\[`. The font needs rounder parentheses, or quoted text needs another monospace face.
6. **Where do the attribute buckets come from?** "Over 4,000 chars" and "over 12 Read calls" need a fixed rule, such as quartiles of all runs, so that the same data always gives the same buckets.
7. **Is the index written one file at a time?** The indexing screen has a Stop button that keeps the files already read, which only works if it is.

## Sample data

All data is invented. The figures are generated from one dataset, so totals, medians, flags and counts agree between screens. The prices in the price table are sample values, not quoted prices. The run list, sign-off list and search counts are illustrative.
