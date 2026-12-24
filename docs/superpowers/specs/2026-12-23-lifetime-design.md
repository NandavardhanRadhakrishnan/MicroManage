# MicroManage: the Lifetime page

Date: 2026-12-23 · Status: approved

Decisions: D-23 (judge tool output across runs and in one run), D-24 (Lifetime replaces the delegation inspector), D-25 (context is rebuilt when the page opens). Feedback F-42. The screens are in `docs/design/lifetime.md`, currently on the branch `design/lifetime`.

## Intent

MicroManage can say what a run cost, but not what an agent had in front of it at each step or what it did with it. Someone debugging an agent needs both: a tool output may be far larger than what the agent went on to use, and a subagent may have to find again what its parent already knew.

Lifetime shows one agent's steps in order, the context at each step, how far the cache reached, and which parts of the context show up again later. Opening a subagent's input compares it with what the parent had at that moment.

## Goals

1. Show each step, what was new to it, and the full prompt it received.
2. Show when each context item arrived, when it left, and its last visible reference.
3. Show how far the cache reached at each step and where it was cut.
4. Show which parts of a tool's output were referenced later: by field for JSON, by line for other text.
5. Show each brief, follow-up and handback against the sender's context and the receiver's lifetime.
6. Take over everything the delegation inspector does, then remove it.
7. Show the same reference data per tool across runs, for the trend.

## Non-goals

- Retry loops, permission denials, truncated responses and run-to-run divergence. They could later become marks on this page.
- Estimating a token count for a single context item.
- Suggesting what to trim.

## Anti-goals

- Calling anything "unused", "wasted" or "ignored". An agent can use something without quoting it, and about 92% of thinking blocks in the sampled transcripts have no text.
- Putting references in Findings. They are hints, and Findings ranks recoverable waste.
- Guessing context for steps whose request was not recorded.
- Making startup slower.

## What the transcript records

Checked on 2026-12-23 against 456 local transcripts, totals only. This corrects `CLAUDE.md` and the 2026-12-20 spec, which say the system prompt and messages are not recorded. In the sample they are recorded by 2.1.317 and later, and not by 2.1.286 and earlier. The versions in between were not seen.

| Line | Fields that matter |
|---|---|
| `api-request` | `id`; `base` (an earlier request's `id`, or none); `keep`; `tail` (message hashes); `shapeHash`; `cacheControl` (paths of the cache markers) |
| `api-request-shape` | `shapeHash`, `shape.system`, `shape.tools` |
| `api-request-blob` | `hash`, `message` (`role`, `content`) |
| `assistant` | `requestRef`, equal to the `id` of the request it answers |

**Rebuilding a request.** Its messages are the first `keep` messages of its `base`, followed by `tail`. With no `base`, they are `tail`. Its system prompt and tools come from the shape.

**Resolving a hash.** Use the blob with that hash. Otherwise the message is on ordinary lines: the hash is the SHA-256 of `{"role", "content"}` as compact JSON, UTF-8, with keys sorted at every level. Candidates are:

- each `user` line, with its content as written, and with string content also tried as one `text` block
- each growing run of consecutive `user` lines, merged into one message
- the content blocks of consecutive `assistant` lines with the same `message.id`, merged

This rebuilt all 17,607 requests in the sample.

**Two traps**

- Sort the keys explicitly. `serde_json` stops sorting them if any crate in the build enables `preserve_order`, so the core tests could pass while the app fails.
- Never recompute a blob's hash to check it. 24 of 4,057 checked blobs did not reproduce, probably because of number formatting. Look blobs up by their `hash` field.

**Coverage is per step, not per run.** 968 of 18,302 real responses have no recorded request, including some in newer files. A step is "not recorded" when its response has no `requestRef`, its request is missing, or any hash does not resolve. It is never partly rebuilt.

**Leaving the context.** 14 requests in 10 transcripts dropped or replaced two or more earlier messages, but only 4 transcripts have a compaction. An item leaves at the first later request that does not contain it, whatever the reason.

**Compaction.** The marker is a `system` line with `subtype: "compact_boundary"`. The app counts `summary` lines instead, and none exist in the sample, so its count is always zero there.

## Definitions

- **Step:** one model response, deduplicated by `message.id`. Responses whose model is `<synthetic>` are not steps.
- **Context item:** the system prompt, the tool definitions, one tool result, one inbound message, one Claude Code note, or the agent's output from one step. A tool result is named after its call.
- **Arrival:** the first step whose request contains the item.
- **Size:** Unicode characters, as `ToolResult.chars` counts them. Images and other non-text parts are listed but not counted. Output size excludes thinking that has no text, and the item says so.
- **New at a step:** items in this request that were not in the previous step's request.

### Cache reach

The prompt's cached part ends at a marker. For each step, `cache_read + cache_write` is the token position of its own last marker, and `cacheControl` gives the item that marker sits on. When a later step's `cache_read` equals an earlier step's position, the cache reached that earlier marker exactly.

| Case | Share of steps | Shown as |
|---|---|---|
| Equals an earlier position | 97.8% | The reach, at that item |
| Zero | 0.1% | Cut to nothing |
| Anything else | 2.1% | Token counts only, with "position not known" |

"Cut short" means the reach is an earlier item than the previous step's marker. When `shapeHash` also changed, say that the system prompt or tool definitions changed. Give no other reason.

### Visible reference

An exact text match between a value in an item and something the agent wrote later. The text searched is the agent's own text and the string and number values in its tool inputs. Thinking is not searched.

**Taking values from text.** Split into runs of letters, digits, `_`, `.`, `/`, `\`, `:` and `-`, starting and ending with a letter, digit or `_`. Keep a run of at least 4 characters that has at least one of:

- a digit
- an underscore
- a lower-case letter followed by an upper-case one
- a slash or backslash
- a dot between two letters or digits

Hyphens alone do not qualify, because ordinary words such as "timing-safe" have them. This also leaves out names such as `x-forwarded-for`, which the mockups show as matched.

**Taking values from JSON.** When the whole result parses as an object or array, each string or number is one value, and its field is its path with array positions removed, such as `files[].label`. Keep a value of at least 4 characters that passes the rule above or contains a space, so `Notice period` counts and `true` or `name` do not. It also needs at least one letter, digit or `_`. A value must match as a whole, not inside a longer run.

- This rule is for tool results only. Every other item uses the text rule on each of its texts: text blocks, thinking that has text, and the strings and numbers in tool inputs and tool definitions.
- A key is not a value, but an item with a value as a key does contain it, so a later item with the same value is not the first. **Changed by D-34:** a key that is data, by the test under "Across runs" that merges it into `*`, counts as a value in a tool result, at the field of the merged path (`files.*`). A coverage report keyed by file path, followed by an edit to that file, is then a reference. This needs a new `RULE_VERSION`, so every summary is redone.
- A number is compared as `serde_json` prints it, so `71.40` is `71.4`.
- Several text blocks in one result are joined with a line break, both to test for JSON and to number the lines.

**Only new values count.** A value belongs to the first item in the agent's context that contained it. A file path that was already in the call that read the file proves nothing about the result.

- "Already in the context" means in the context when the item arrives. After the item a value belongs to has left, for example at a compaction, the next item to bring the value back owns it. Otherwise a file read again after a compaction would have nothing new to trace.
- A reference counts only while its item is in the context, from its arrival until it left. Steps in between whose request was not recorded still count, because what the agent wrote there is in the transcript. Another item that holds the same value and stays does not take it over.
- An item can be in the transcript before a step that was not recorded, and arrive only at the next recorded one. What the agent wrote at the unrecorded step is not searched for it, because nothing shows that the item was there. Its counts are then a minimum, and with no match the outcome is "not known".
- When the first steps after a compaction were not recorded, the items from before it still count as in the context until the next recorded step.
- A run with no recorded step has no references. Its system prompt and tool definitions are not known, so nothing can be called new.

That gives four outcomes, and the page must keep them apart:

| Outcome | Meaning |
|---|---|
| Last visible reference: step N, K of M values | A new value appears later |
| No visible reference | It had new values and none appears later |
| Nothing new to trace | Every value was already in the context |
| Not known | No match was found, but a step that may already have had the item was not recorded |

The third is not in the mockups, but 57% of results under 1,000 characters fall into it, such as edit confirmations. Drawing them as "no visible reference" would be misleading.

With this rule, 82% of results over 10,000 characters have some visible reference, but only 9% of their values do. **The share is the useful number, so show it wherever the last reference is shown.** The finished rule gave 80.5% and 8.5% over 1,242 such results on the same day, and 58.2% of the short results had nothing new. Shares by line or field count only the lines or fields that hold a new value, the same way M counts only new values.

One known effect: line numbers from 1000 up, which the Read tool prints, have 4 digits and count as values.

The minimum of 4 characters is a fixed part of the definition. It is not tuned per run, and the help text states it.

### Handoff links

Two agents, one message, and two kinds of link:

- **In the message (a hint):** a value appears in both the message and an item in the sender's context when it sent. The "only new values" rule does not apply here, since the question is what the sender had. A value in many items links its two newest, and the count of all of them is shown.
- **Found again (exact):** the receiver made a call with the same `call_key` as one the sender had finished before sending, after the message arrived and before the next one. Use `detect.rs`'s key and flags. Where no detector covers it, label it "Same call". The detectors do not change.

For a handback, the child is the sender.

## Approaches

| Approach | Trade-off | Outcome |
|---|---|---|
| **Rebuild when the page opens** | The index stays small and a rule change needs no re-index. The page reads and parses the run's files each time. | **Chosen (D-25)** |
| Rebuild while indexing | Pages open from stored data, but the index grows, the first index slows down, and every rule change re-indexes everything. | Rejected |

| Placement | Trade-off | Outcome |
|---|---|---|
| **Its own page, opened from the run timeline** | Room for long agents, and works for the main agent. | **Chosen** |
| Inside the delegation inspector | The main agent has no brief, and the inspector already has three columns. | Rejected. Lifetime replaces it instead (D-24). |
| A tab under the run timeline | Too short for an agent with hundreds of items. | Rejected |

## Parts

**`micromanage-core`**

- `context`: parses the three request lines, rebuilds each step's request, and turns it into items with arrival, departure, size and source lines. It reads the files itself and is not part of `Transcript`, so the index does not grow.
- `lifetime`: steps, new items, cache reach, and the per-step "not recorded" state.
- `references`: values, first owner, later matches, and shares by field or line.
- `handoff`: the two sides and their links.
- `tool_output`: the stored summary for the across-runs view.

Every number and match carries its `Source` lines. The app computes nothing.

**`micromanage-app`**

- The Lifetime page: Items and Stacked, sort by arrival or size, step card, line pane, handoff view, flag bar.
- Entry points: an agent's name on the run timeline, and a flag in Findings, which opens the flagged call.
- When Lifetime covers the brief, follow-ups, actions, handbacks, flags, stepping, "View both calls" and "Show in timeline", `inspector.rs`, `Page::Inspector` and its unused strings go.

**Across runs**

- After startup, a background pass at low priority writes one summary per tool output to its own table: tool, run, agent, step, time, source line, size, new values, referenced values, and the same two counts per JSON field.
- Rows are redone when the file's size or modification time changes, or when the rule's version number does.
- The table is read only by the Tool outputs view. `Index::sessions` and the startup snapshot never touch it.
- The view shows how many outputs are summarised so far, so a partial result never looks complete.
- MCP tools are separate tools by full name.
- The view is briefed in `docs/design/tool-outputs-brief.md` (T-58). It shows one agent group at a time, using the Agents page's pickers (D-33).
- A tool's share is the sum of its referenced values over the sum of its new values, over the outputs in view, so large outputs weigh more. Over time, the same share is taken per week.
- Across outputs, object keys that are data are merged into one field, `*`: keys made only of digits, and keys that look like paths, versions, dates or ids (see "As built (T-60)"). So `files.src/a.ts.lines` and `files.src/b.ts.lines` are one field, `files.*.lines`. Without this, one tool in the sampled transcripts had about 865 fields, most of them row numbers. Line counts are not compared across outputs, because line 5 of one output has nothing to do with line 5 of another.

As built (T-59):

- `tool_output::summaries` reads each `ToolResult` item of a Lifetime. Its counts are the item's own `Trace`, so a summary and the Lifetime page cannot disagree. Its line is the item's first source line.
- Three tables: `output_files` (one row per transcript file, with the size, modification time and rule version it was made from), `tool_outputs` and `output_fields`. A schema change keeps them, because each file is checked on its own. Files that leave the index lose their rows.
- A file that cannot be read is stored with its error and counts as done and failed. It is not retried until it changes.
- `Index::output_progress` counts files, not outputs, because the number of outputs in a file is not known until it is read. The view should say "N of M transcripts summarised" and name the failed ones.
- The pass runs on its own thread after each snapshot is in, one file at a time. After each file it rests as long as the file took, so it uses at most half of one core. A refresh stops it after the file being written, and the next snapshot starts it again.
- Measured on 4,650 copied fixture files (56 MB): indexed startup had a median of 107–110 ms with full tables and 107–122 ms with empty ones. The pass took 1.4 s without rests and 6.0 s with them, and reading all 3,600 summaries back took 12 ms.

As built (T-60):

- **The key rule.** A key is data, merged into `*` and counted as a value at its merged field, when it is all digits, holds a `/` or `\`, has a dot between two letters or digits (`a.ts`), or holds a digit and a `-` or `:` (dates, times, ids). Plain words, `snake_case` and `camelCase` stay field names, so `by_file` is a field and its keys are values. The merged field records whether its keys were numbers, paths or both, which the Fields tab shows as "keys are numbers" and "keys are paths". `RULE_VERSION` is 2, so every transcript is summarised again once.
- **Results with no rebuilt context.** An older run's Lifetime has no items, so it used to store nothing. Now each of its tool results gets a summary from the transcript alone: the tool from its call, the step after the call, its size, and Not known. A result whose call is in no step is left out.
- **The table rebuild.** `output_fields` gained `keys`. A database without it has the three output tables dropped and made again, empty, and the pass fills them.
- **Status per file.** `Index::output_status` lists every parsed file with whether its summaries are current and its error. The view counts progress over the projects in the picker and names failed files by path, with why.
- **Runs to outputs.** `RunRow.file` is the agent's transcript, which is what summaries are keyed by, and `RunRow.claude_code` is its newest Claude Code version, for the notice on older runs.
- **The view** reads the summaries and the status off the UI thread when the tab opens, again every 2 seconds until all are summarised, and when the index changes. A new scope or selection recounts from what was read. A read and a count are separate tasks, so a recount never stops a read under way, and a read is counted for the scope in view when it lands.
- **Every number opens its lines.** The rollup keeps the outputs behind each count: per outcome, per week, per field, the JSON outputs, and the output whose size is the median (a nearest-rank median is one output). Their lines are made once per count, off the UI thread, with one shared name per file, so a frame only clones pointers.
- **Text or JSON** is said only when known. A tool is JSON when an output has a field with a new value, and text when an output has new values and no field. When every output had nothing new or is Not known, the pane shows no kind tag and does not say it returns text.
- **Opened items on the Lifetime page** count values, the same unit as this view: "3 of 5 values referenced", where it counted lines or fields before.
- **Measured** in release on the fixtures plus one generated 3,000-step session (35 files, 17 MB): startup, timed as `--smoke` runs on an indexed folder, had a median of 889–901 ms before and 890–901 ms after (two rounds of five). With 3,072 outputs, the tab showed its table within 0.9 s of the click. On 60 generated sessions of 500 steps (164 MB, 30,000 outputs), in release: all were summarised in under 2 minutes, the tab showed its table within 0.4 s, building the view's elements took about 0.4 ms a frame, and the app held 157 MB. One generated agent of 25,000 steps (143 MB in one file) was still being summarised after 2 minutes, using 5 GB, because its Lifetime is built whole.

Differences from `docs/design/tool-outputs.md`:

1. **The table has a third width.** Below the width of five columns it keeps Tool, Outputs and Referenced, as the boards with a tool open draw it.
2. **The notice for older runs sits above the table,** across the view, not under it.
3. **Tab does not move focus** between the table and the lists. J and K move between outputs once one is selected, and Esc clears it, then goes back to All tools.
4. **The output list shows every output** in a virtual list that fills the rest of the pane. A selected output is kept by its file and call, so it stays selected as outputs are added.
5. **Three strings were added** for one: "1 tool", "1 output" in the small-sample note, and "From 1 JSON output".
6. **An output's values, "1 of 2",** are one number that opens its line, so the referenced count is not drawn apart in blue.
7. **The week counts under the chart are elements,** not painted, so each opens that week's outputs.
8. **The JSON or Text tag has its own Format column** in the table, after Tool, not in the detail pane's title, so JSON tools can be found at a glance. It stays at every width. To make room, Tool is 150 px, Outcomes 116 px and By week 74 px, so the columns still drop at the same pane widths.
9. **The Fields rows scroll under their header** within the space the pane gives them.

## Differences from the design files

`docs/design/lifetime.md` stands, except:

1. **Older runs do have cache token counts.** Its "not recorded" board says they don't. Show the counts. Only the position is unknown.
2. **"Nothing new to trace" and "not known"** are outcomes of their own, as above. Both are solid bars without marks, because a pale bar says that no reference was found.
3. **Long names are shortened in the middle,** so rows such as `mcp__repo_index__callers src…` can be told apart.
4. **"Not recorded" can apply to single steps,** not only to a whole run.
5. **Cache position can be unknown** for a step, as above.
6. **The nav bar** uses the current tabs, not Sign-off.
7. The boards still in the older layout (opened handback, cache cut, compacted, not finished) are built in version B, as `lifetime.md` says.
8. **Notes are named by their own first line,** without a leading `<system-reminder>`. The boards' names would need guessing.
9. **Prompt lists every item in prompt order** with its first 240 characters. A click opens a tool result or a handback with its references, and the transcript line of any other item, which holds the full text.
10. **The compaction notice does not give a summary's size.** Nothing in the parsed data says which item is the summary.
11. **Notices about one step sit at the top of the step card.** Notices about the whole agent sit under the header.
12. **Stacks follow the order of the prompt,** not strict arrival. The two differ only when something early is replaced, such as the tool definitions. Prompt order keeps the cached part in one piece.
13. **Items never groups its rows by kind.** A text in the boards said it does at 400 steps, but `lifetime.md` keeps one bar per item.
14. **Values in an opened item have a solid blue underline,** not a dashed one, which GPUI cannot draw under text.

## Testing

- Synthetic fixtures only, committed to the repo. Never read the real `~/.claude`.
- Fixtures: a blob message, each kind of merged line, a changed shape, a cache cut, an unknown cache position, a compaction, a drop without a compaction, a step with no request, an unresolvable hash, and an old run with no requests.
- The hashing test runs both for core alone and for the whole workspace. The app turns `preserve_order` on, so only the workspace run catches a missing sort.
- The value rule has a table of kept and rejected examples.
- The same input gives the same output twice.
- Opening a Lifetime page and startup time are measured before and after, on a large transcript folder.

## Left to the builder

- Module names and struct shapes.
- How the run's files are read off the UI thread, and whether the last page opened stays in memory.
- How the value search is made fast for agents with hundreds of items.
- The background pass's batch size and pacing.
- Animation details for switching modes and sorting.

## Build order

1. T-39, the startup delay, so later work is measured against a good baseline.
2. The compaction fix.
3. Rebuilding requests, then steps, items and cache.
4. The page: Items for short agents, then Stacked and long agents.
5. References in core, then on the page.
6. The handoff view, then flags and removing the inspector.
7. The across-runs view: design, stored summaries, screen.

Search (T-38, T-43 to T-47) is committed and `design/lifetime` is merged before any of this starts, because they touch the same files.

Implementation uses Codex with `gpt-6.3-astra` at medium effort, one task per session.
