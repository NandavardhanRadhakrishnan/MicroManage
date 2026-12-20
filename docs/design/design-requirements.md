# Design brief: MicroManage

You are designing the UI for MicroManage, a free, local, native desktop app for developers who run the same Claude Code agents over and over (for example a `code-reviewer` subagent run dozens of times). It reads finished Claude Code transcripts and calculates where time and tokens went, and how an orchestrator agent delegated work to its subagents. Think of a profiler or Kibana Discover, not a marketing dashboard.

## Ground rules

- **Show, don't judge.** Never score a run or label anything better, worse or improved. Don't use green and red to mean good and bad. Differences between runs get one neutral highlight colour, and the user decides what is good.
- **No persona.** The name is a joke. The UI has no mascot, quips or themed copy, only plain, precise labels.
- **Every number is clickable** and opens the exact transcript lines it came from. Design that affordance once and reuse it everywhere.
- **Tokens first.** Dollar figures go in a secondary column labelled "est."
- **Honest states.** "unparsed (version X)" and "unknown version" are first-class and always visible, never hidden or smoothed over.
- **No AI features.** No "summarise", no chat box, no "ask about this run".

## Platform

- Native desktop app for Windows, macOS and Linux, built in Rust with GPUI and gpui-component (the toolkit behind the Zed editor).
- gpui-component provides virtualised data tables, lists, tabs, split panes, inputs and basic charts. The waterfall and heatmap will be custom-painted, so draw them precisely: axes, bar heights, label rules.
- Target window size is 1440×900, and the layout must stay usable at 1280×800.
- Light and dark themes.
- Dense and keyboard-friendly, like a professional developer tool.

## What the data looks like

- A **project** contains **sessions**. A **run** is a top-level session that spawned at least one subagent.
- A run has an orchestrator and subagents. Each subagent has an agent type, a model, a brief (what the parent asked) and a handback (what it returned). Subagents can be nested.
- An agent has turns, and turns contain tool calls. Each tool call has a tool name, a target (file path, URL, search pattern or query), a start and an end.
- Time per agent is split into **model**, **tools** (per tool), **waiting** (on the user, the coordinator, or a permission prompt) and **other**.
- Tokens per agent and per turn: input, cache read, cache write, output, thinking.
- Run attributes: project, branch, model, agent definition version (a git commit or "unknown version"), CLAUDE.md version, Claude Code version, brief length, tool counts, start time, duration.

## Screens

1. **Awaiting sign-off.** New top-level sessions land here, because the app never guesses that a session is finished. Actions: mark finished (one or many) and open anyway. A toggle shows sessions with no subagents, which are hidden by default.
2. **Run breakdown.** A waterfall of the orchestrator, subagents and tool calls on one timeline, nested by spawn, with bars coloured by time category. A summary strip splits total wall time into model, tools, waiting and other. Make waiting obvious, because it can be about 85% of a subagent's wall time. Add a token table per agent and per turn.
3. **Agent history.** All runs of one agent type (the orchestrator is grouped per project). Show a table of duration, tokens and tool mix, a trend over time, and a heatmap of runs over time against duration or tokens. Drag-selecting the slow or expensive runs opens an "in selection vs rest" panel. It lists the attributes that are more common in the selection, with counts on both sides, for example "model = X: 9 of 10 selected vs 12 of 80 rest". It shows counts only, never a verdict.
4. **Delegation inspector.** For one subagent, show three columns: brief, actions (the child's tool calls in order) and handback. The parent's follow-up messages to the child also appear. Flags are tags on specific calls, and each links to both calls involved:
   - *Rediscovery:* the child repeated a call its parent already made.
   - *Sibling overlap:* another subagent of the same parent made the same call or touched the same file.
   - *Repeated work:* the parent redid the child's call after the handback, or spawned the same agent type again for the same work.
5. **Before / after.** Pick an agent type and two versions of its definition (or of CLAUDE.md). Show plain numbers side by side: run count, median and p90 duration, tokens by category, tool mix. Show the text diff of the definition. List "unknown version" runs separately.
6. **Search.** Kibana Discover style: a query bar, a histogram of matching events over time, a left sidebar of fields with their top value counts (click one to filter), and result rows that expand to the raw transcript line.
7. **Source view.** Where every number lands: the transcript lines behind it, highlighted, with file name and line numbers.
8. **Supporting screens:** first-run indexing progress, an empty state (no transcripts found, showing the folder that was searched), and settings (transcript folder, editable price table).

## States to draw

- Empty, and indexing in progress.
- A run marked "unparsed (version X)", with its reason.
- A run with "unknown version".
- A subagent that hasn't finished.
- A session with no subagents.
- A very long run: hundreds of tool calls in the waterfall.
- Deeply nested subagents.

## Sample data

Use realistic but invented data:

- Projects: `acme-api`, `docs-site`.
- Agent types: `code-reviewer`, `test-writer`, `explorer`.
- Tools: Read, Grep, Bash, Edit, WebFetch, Agent.

Never use real people, real machines or real file paths.

## Deliverables

Produce the files listed in the handoff below.
- Screens as PNG, at least the waterfall and heatmap in both themes.
- Colour, type and spacing tokens, with one fixed colour per time category.
- An interaction map: navigation, selection and drill-down, plus keyboard shortcuts if you add any.
- A note for each screen saying which parts are standard table, list or chart widgets and which must be custom-painted.

---

# Handoff into the repo

Everything goes under `docs/design/`, committed:

| Path | Contents |
|---|---|
| `design-requirements.md` | This brief, as given to Claude Design. |
| `README.md` | An index mapping each screen to its images and to the v1 goal it covers, the decisions made while designing, and open questions. |
| `screens/NN-name.png` | One per screen, light theme. Add `NN-name.dark.png` for at least the waterfall and heatmap. |
| `states/name.png` | One per state in "States to draw". |
| `tokens.md` | Colours (hex, light and dark), the time-category colours, type scale, spacing, radii. |
| `interactions.md` | Navigation map, selection behaviour, how a number opens its transcript lines, shortcuts. |
| `widgets.md` | For each screen, which parts use gpui-component widgets and which are custom-painted. |
| `export/` | The Claude Design export (HTML and so on). Reference only, never shipped. |

**Done when:**

- Each of the six v1 goals has at least one screen.
- Every state above is drawn.
- `tokens.md`, `interactions.md` and `widgets.md` exist.
- Everything is committed.
