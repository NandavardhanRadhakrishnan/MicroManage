# Design brief: the Tool outputs view

MicroManage is a native desktop app for developers who run the same Claude Code agents over and over. It reads Claude Code transcripts and calculates what happened. It already has a design: use the look, tokens and shared parts of the existing MicroManage UI canvas (the Big Board design system), including the Lifetime page.

You are designing one new view, **Tool outputs**, on the Agents page (screen 03, Agent history). This brief says what the view must let someone do and what data exists. **How it looks and works is yours to decide**, including the layout, the form each kind of data takes, and what is visible first.

## Who it is for

A developer who built an agent, and often its tools. The Lifetime page already shows, for one run, which parts of a tool's output the agent referenced later. This view shows the same thing across every run of one agent group, so they can see the trend: which tools keep returning far more than the agent goes on to use, and which JSON fields it never uses. With that they can trim a tool's output, change its parameters, or change the agent's brief.

## What someone must be able to do

1. See, for each tool the group used, how many outputs there were, how large they were, and what share of their new values the agent referenced later.
2. See how that share changed over time, with the agent's definition changes marked, as on the Trend tab.
3. For a tool that returns JSON, see which fields were never visibly referenced, and which were, across all its outputs.
4. See the outputs behind any number, and open one in its run's Lifetime page, at the step where the output arrived.
5. Always see how much of the data is summarised so far, so a partial result never looks complete.

## The data

**Scope.** One agent group at a time, such as `code-reviewer`, in the project the page's picker has chosen. These are the Agents page's existing pickers. Decision D-33.

**Summarising.** After startup, the app summarises tool outputs in the background, one transcript at a time, at low priority. A full pass can take seconds or minutes. Progress is counted in transcripts, not outputs, because the number of outputs in a transcript is not known until it is read: "N of M transcripts summarised". A transcript that cannot be read is stored with its error, and counts as done and failed. The failed ones must be nameable. When the reference rule changes, every summary is redone, so the view can be partial again later.

**Tool.** A full tool name. MCP tools keep theirs, such as `mcp__repo_index__callers`, so each one is its own tool. Names can be long. A group can have over 80 tools, and many of them have fewer than 5 outputs.

**Output.** One tool result in one run. It has:

- the run, the agent, the step where it arrived and when;
- its size in **characters**. There is no token count for a single output, so never show one;
- its count of **new values**: distinctive values, such as `rate_limit.rs:88` or `71.4`, that were not already in the agent's context;
- how many of those were **referenced**, meaning written again later by the agent;
- one of four outcomes, which must stay apart:

| Outcome | Meaning |
|---|---|
| Referenced, last at step N | At least one new value appears later |
| No visible reference | It had new values and none appears later |
| Nothing new to trace | Every value was already in the context, as for most edit confirmations |
| Not known | No match, but a step that may already have had the output was not recorded |

**Share.** For a tool, the share is all its referenced values divided by all its new values, over the outputs in view. Large outputs weigh more, which is the point when looking for bloat. Over time, the same share is taken per week.

**Fields.** Only outputs that are JSON have fields, about 4% of all outputs. A field is a path with array positions removed, such as `files[].label`. For each field across a tool's outputs: how many outputs had it, its new values, and how many of those were referenced. Object keys that are data rather than names are merged into one field: keys made only of digits, and keys that would themselves count as a value, such as file paths. So `rows.100[]` and `rows.101[]` become `rows.*[]`, and `files.src/middleware/keys.ts.lines.covered` becomes `files.*.lines.covered`. Without that, one tool can have hundreds of fields. Other text outputs are counted by line, but line 5 of one output has nothing to do with line 5 of another, so non-JSON tools have a share but no field list.

**Older runs.** Runs from older Claude Code versions did not record the agent's prompt. Their outputs have sizes but no references, and count as "not known". They must stay visible.

## Rules

- **"Referenced" is a hint, not proof.** An agent can use something without quoting it. Say "no visible reference". Never say "unused", "wasted", "ignored" or "bloated".
- **Exact facts and hints look different,** as on the Lifetime page. Counts of outputs, sizes and dates are exact. The share, the referenced counts and the outcomes are hints, in the `hint` style.
- **Show, don't judge.** No scores, no ranking of tools by how bad they are, and no red and green for good and bad. The list starts with the tools that have the most outputs, and can be sorted by any column.
- **Small samples stay visible.** A tool with 2 outputs is listed with its count clearly shown, not hidden or greyed out.
- **Every number opens the transcript lines behind it,** using the existing number affordance.
- **No persona and no AI features.** Labels are short and plain.
- The minimum value length of 4 characters is fixed, and the help text says so, as on the Lifetime page.

## Where it sits

On the Agents page, beside Heatmap and Trend, sharing the page's group and project pickers and its bottom bar. How it sits next to them, and whether the runs table below stays, is yours to decide. Whether selecting runs in the heatmap narrows the view is also yours. If it does, the selection must be obvious.

## Platform

- Native, built in Rust with GPUI and gpui-component. Tables, lists, tabs, split panes and text are ready-made. Anything else is custom-painted, so draw it precisely.
- 1440×900, still usable at 1280×800. Light and dark.
- Dense, and fully usable from the keyboard.
- Every separator between panes can be dragged.
- Every text goes into the strings file with a key, like the other screens.

## States to draw

- `code-reviewer`, every transcript summarised, the tool list.
- A text tool opened, such as Read: its share over time and its outputs, with no field list.
- A JSON tool opened, `mcp__ci__coverage_report` in the `test-writer` group: its fields, a few referenced and many never, including merged fields such as `files.*.lines.covered`.
- Summarising in progress: 41 of 124 transcripts, 2 of them failed and named.
- A tool with only 2 outputs.
- A group whose runs are all older: sizes and counts, but every outcome "not known".
- A group with no tool outputs at all.
- The first state in dark, and at 1280×800.

## Sample data

Invented only. Reuse the existing sample data: `code-reviewer` in `acme-api` with 90 runs, its tools (Read, Grep, Bash, WebFetch, Agent), the run "Review the rate-limit middleware change and add the missing tests", and its definition versions `a41f0c2` and `c7e92d1`. The JSON tool is the invented `mcp__ci__coverage_report` that `test-writer #1` calls in that run. Its result on the Lifetime page (38,420 characters, opened in "Tool result opened: referenced fields") is one of its outputs, and only a few of its fields are referenced. Numbers must agree with the Agents page and the Lifetime page. No real people, machines or paths.

## What to deliver

1. If you see two genuinely different ways to do this, show both for the first state and the JSON tool opened, and say which you prefer and why. Otherwise, show the one.
2. The states above, for your preferred version.
3. A short note covering what the eye should land on first, how someone moves through the view and into a Lifetime, which parts are custom-painted, and anything in this brief that got in the way of a good design.
