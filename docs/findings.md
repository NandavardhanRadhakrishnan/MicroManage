# Reading findings

Open a chat in **Runs**. The panel below the timeline starts with findings. Select a value to inspect the evidence. Ratios compare each agent with its group in other sessions. The next section lists measures by agent. A result size counts text characters. The 25,000-token cap uses different units, so the app cannot tell from a character count whether a result reached it.

**Findings** (Ctrl+1) combines costs by group, kind and target. Frequency counts distinct sessions, even when several agents repeat the same call. Time costs appear in descending order, followed by modelled cache rewrites in descending token order.

- A repeat costs the duplicate's elapsed time from call to result. Missing results contribute no measured time. Several matches for one duplicate count once.
- Failed tools carry their elapsed time. The first failure in a response carries that response's usage, including cached tokens. Parallel tools share the response.
- Permission time follows the timeline's attribution of overlapping calls. A call can appear under multiple kinds, so the rows should not be added into a single savings estimate.
- Cache rewrites are a model. A match requires an earlier write of the same token count by the same agent type. Each portion stays live for five minutes or one hour according to its original TTL. Unspecified writes use five minutes. Matching counts cannot prove that the text was identical.

## Checking a finding

Open a finding in either view. **Why this was flagged** gives the rule for the current match, the participating agents and calls, and the cost charged for that occurrence. Click an evidence timestamp to jump to the line. For totals covering several occurrences, use the match arrows to inspect each one. On a delegation flag, **Open the flagged call** opens the agent's Lifetime page at the step of that call, with the flag selected. The flag bar under the items says what matched, and **View both calls** shows the earlier call above the flagged one.

Sibling overlap means two children of the same parent matched on tool and target or touched the same file. A read and an edit can match on path alone. Calls need not overlap in time.

## Filtering by agent

In **Findings**, click the center of **Project** to search folders, then open **Agent** to search names within that project. The arrows step through each list. Selecting an agent scopes costs and frequencies to that type within the project, even if you edited its groups. **All agents** restores the project roll-up. Changing projects clears the agent selection. **All projects** restores the full group roll-up. Worktrees share their parent project.

In **Runs**, click a timeline name to see findings, ratios and measures for that instance. Selecting a call also scopes the panel to its lane. **All agents** clears the timeline selection and restores the whole chat. Evidence can still include a matching call from another agent or a previous cache write.

## Correcting groups

Under **Findings**, open the group editor. Select members individually, by group or by exact brief. Assign the selection to an existing name to merge it, or a new name to split or rename it. Each agent run belongs to one group. Corrections apply to the selected records. Future chats start with the agent name unless labelled.

**Agents** uses the same groups for run history, weekly trends and version comparisons. Choose **Project** first, then **Agent** to select a group within that project. Changing projects resets the selection to **All agents**. Click either selector to search or use the arrows to step through options. **Runs** has the same searchable project selector. Deltas compare selected runs with the remaining runs in that view. Main sessions start together under `orchestrator` across projects. Each run keeps its original definition version when you move it.

Exclusions affect baselines only. The median and p90 use eligible agent runs outside the current session, starting with one peer. Missing denominators contribute no sample. Group corrections live in `groups.toml` alongside `settings.toml`.

## Optional Claude Code label

For a reusable label, save the following text in a Claude Code command file such as `.claude/commands/review-label.md`.

```text
Use the Bash tool once with exactly this command and no other shell text.
: micromanage review
```

Run `/review-label` during a chat. The Bash command is a no-op. MicroManage reads the recorded tool call. The last exact marker in the parent transcript labels the whole session. Use letters, digits, underscores, dots or hyphens. Manual group assignments take precedence.
