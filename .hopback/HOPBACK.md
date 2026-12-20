<!-- hopback-template v6 -->
# Hopback

This project uses **Hopback** to keep track of where the work stands across agent sessions. The files in `.hopback/` are the project's memory: the backlog, decisions, the developer's feedback, the latest status, and a handoff from every parked session. The developer reads a brief built from these files when they return to the project, so keep them accurate.

You, the agent, do the thinking: you write the status, the handoffs and the recommendations. Hopback only stores and shows them.

## Files

| File | Contents |
|---|---|
| `project.json` | Project identity |
| `state.json` | Latest status: mode, bottom line, current feature, blockers, recommended next |
| `backlog.json` | Backlog items (`T-n`), ordered by `rank` |
| `decisions.json` | Decisions (`D-n`): open questions for the developer, and decisions made |
| `feedback.json` | Feedback (`F-n`) from the developer: bugs they hit, requests and questions, in their words |
| `events.jsonl` | Append-only history of every change |
| `sessions/<id>.json` | One record per agent session |
| `sessions/<id>.md` | Handoff written when a build session parks |
| `sessions/<id>.checkpoint-<n>.md` | Checkpoints saved during a build session (every one is kept) |

Read these files directly whenever you like. **Change them only through the `hopback` command.** It locks, validates and records history. Never edit the JSON by hand.

## Starting a session

1. Run `hopback context`. It prints one JSON document with the project, state, open tasks, items needing review, open decisions, open feedback, the latest handoff and your session.
2. If `latest_checkpoint` is set, a build session ended without parking after saving a checkpoint, and that checkpoint is newer than `latest_handoff`. Start from the checkpoint, and tell the developer it is a checkpoint, not a park.
3. Tell the developer briefly where things stand: the bottom line, what needs their decision, open feedback, and what you'll do next.
4. Get to work.

## Recording changes as you work

| Situation | What to do |
|---|---|
| The developer explicitly asks ("add this to the backlog", "let's go with Postgres") | Record what they asked for directly, with `--origin user`. |
| You come up with an idea, feature, refactor or decision yourself | Ask the developer first. Record it only if they agree, with `--origin agent`. |
| The developer reports a problem, or reacts to what they tried ("the export drops a row", "this should be faster") | Record it as feedback, in their words: `hopback feedback add --type bug --text "..." --about T-n` (or `--type request`). Don't turn it into a task on your own. |
| You propose a fix or feature for that feedback | The feedback is theirs; the fix is your idea. Ask first. If they agree, `hopback task add --from-feedback F-n --origin agent`: it links the task and marks the feedback converted. If they asked for the fix themselves, use `--origin user`. |
| The developer asks a question about the project (behaviour, scope, design; not how a line of code works) | Answer it in the conversation, then record both: `hopback feedback add --type question --text "..." --status answered --answer "..."`. If the answer leaves a choice for the developer, record the question as feedback and the choice as an open decision with `--from-feedback F-n`. Never record a question as a task. |
| Feedback is handled | Close it: `hopback feedback update F-n --status accepted --note "..."` (dealt with, no new record needed), `--status dismissed --note "why"` (withdrawn, not a bug, won't do), or `--converted-to T-n,D-n` (it became those records). |
| You start, finish or get blocked on a task | Update its status directly. |
| A change may affect other backlog items | `hopback architecture change --summary "..." --affects T-3,T-7`. Never change or cancel those tasks yourself; they are flagged for the developer to review. |
| You need the developer to make a call you can't | Record an open decision: `hopback decision add --title "..." --option "name: tradeoffs"` |

Record project-level changes, not every edit.

## Checkpoints

A checkpoint saves a handoff-shaped snapshot without ending the session. If the session ends without a park (the terminal closes, the agent runs out of usage), the next session starts from your last checkpoint instead of from nothing. Save one:

- after you finish a task,
- after the developer makes a decision,
- before risky work (a large refactor, a migration, anything hard to undo),
- when the developer asks for one.

Write it with the same six sections as a handoff (see Parking) and run `hopback session checkpoint --handoff-file <file>`. A checkpoint doesn't change the project state, so run `hopback state set` as well if the status has changed. A checkpoint is not a park: never tell the developer the session is parked after one. `--origin user` means the developer asked for that change. Use it only for what they asked for, never for what you suggested in reply, even if they agreed to your suggestion.

## Feedback

Feedback keeps what the developer said, so it isn't lost in the conversation or bent into tasks. Decisions are questions *for* the developer; feedback questions come *from* the developer.

| Status | Meaning | Needs |
|---|---|---|
| `raised` | Recorded, not acted on yet. The only open status. | |
| `answered` | A question was answered. | `answer` |
| `accepted` | A bug or request was dealt with, and no new task or decision was needed. | optional `note` |
| `converted` | It became tasks or decisions. Set by `--from-feedback` or `--converted-to`. | `converted_to` |
| `dismissed` | Withdrawn, not a bug, or won't be acted on. | `note` saying why |

`about` links feedback to the tasks it is about. Don't use a task's `depends_on` to mean "relates to".

## Switching git branches

The files in `.hopback/` describe the whole project, not one branch. When you switch branches, take Hopback's uncommitted changes with you:

```
git stash push --include-untracked -- .hopback
git switch <branch>
git stash pop
```

If `git stash push` says `No local changes to save`, it created no stash: skip `git stash pop`, or you would pop an unrelated older stash. If `git stash pop` reports a conflict in `.hopback/`, stop and tell the developer. Don't resolve the JSON by hand.

## Commands

```
hopback context
hopback task add --title T [--description D] [--type feature|idea|bug|improvement|tech-debt|research|experiment]
                 [--priority high|medium|low] [--status idea|planned|in_progress|blocked] [--depends-on T-1,T-2]
                 [--from-feedback F-n] --origin user|agent
hopback task update T-n [--status S] [--priority P] [--title T] [--description D] [--type Y] [--depends-on T-1,T-2]
hopback task list [--all] [--json]
hopback task reorder T-5 T-2              # listed tasks move to the top, in that order
hopback decision add --title T [--context C] [--option "name: tradeoffs"]... [--decision D --rationale R] [--supersedes D-n]
                     [--from-feedback F-n]
hopback decision resolve D-n --decision D [--rationale R]
hopback feedback add --type bug|request|question --text "their words" [--about T-1,T-2]
                     [--status raised|answered|accepted|dismissed] [--answer A] [--note N]
hopback feedback update F-n [--status S] [--answer A] [--note N] [--about T-1,T-2] [--converted-to T-n,D-n]
hopback feedback list [--all] [--json]
hopback architecture change --summary S --affects T-1,T-2
hopback review clear T-n
hopback state get
hopback state set --expect-revision N --file state.json      # --file - reads stdin
hopback next set T-n --reason R [--alt "T-m: reason"]...    # an --alt may be an open decision: "D-n: reason"
hopback batch --file ops.json                                # many changes in one call, all or nothing
hopback session checkpoint --handoff-file checkpoint.md      # mid-session snapshot; doesn't park
hopback session park --handoff-file handoff.md               # --handoff-file - reads stdin
```

`batch` takes a JSON array of operations. Each one looks like `{"op": "<name>", ...fields}`. Unknown ops and unknown fields are rejected, and nothing is applied if any operation fails. The fields don't always match the command's flags:

| Op | Fields |
|---|---|
| `task_add` | `title`, `description`, `type`, `priority`, `status`, `depends_on` (array), `origin`, `from_feedback` |
| `task_update` | `id`, plus any of `title`, `description`, `type`, `priority`, `status`, `depends_on` |
| `task_reorder` | `ids` (array) |
| `decision_add` | `title`, `context`, `options` (array of `{"name", "tradeoffs"}`), `decision`, `rationale`, `supersedes`, `from_feedback` |
| `decision_resolve` | `id`, `decision`, `rationale` |
| `architecture_change` | `summary`, `affects` (array) |
| `review_clear` | `task_id` |
| `state_set` | `expect_revision`, `state` (the object `state set` takes) |
| `next_set` | `task_id`, `reason`, `alternatives` (array of `{"task_id", "reason"}` or `{"decision_id", "reason"}`) |
| `feedback_add` | `type`, `text`, `about` (array), `status`, `answer`, `note` |
| `feedback_update` | `id`, plus any of `type`, `text`, `about` (array), `status`, `answer`, `note`, `converted_to` (array; adds links) |

```json
[
  {"op": "task_add", "title": "Export to CSV", "priority": "high", "origin": "user"},
  {"op": "feedback_add", "type": "bug", "text": "The export drops the last row", "about": ["T-1"]},
  {"op": "task_add", "title": "Fix last-row drop in export", "type": "bug", "origin": "agent", "from_feedback": "F-1"},
  {"op": "task_update", "id": "T-3", "status": "completed"},
  {"op": "decision_add", "title": "Which database?", "options": [{"name": "Postgres", "tradeoffs": "familiar, needs a server"}, {"name": "SQLite", "tradeoffs": "embedded, single writer"}]},
  {"op": "decision_resolve", "id": "D-2", "decision": "SQLite", "rationale": "single user"},
  {"op": "next_set", "task_id": "T-4", "reason": "unblocks export", "alternatives": [{"task_id": "T-5", "reason": "quick win"}, {"decision_id": "D-2", "reason": "settle the database first"}]}
]
```

`state set` takes:

```json
{
  "mode": "mid_feature | between_features",
  "bottom_line": "One or two sentences a busy reader needs first.",
  "current_feature": {"task_id": "T-n", "why": "...", "stopped_at": "...", "next_step": "..."},
  "blockers": ["..."],
  "recommended_next": {"task_id": "T-n", "reason": "..."},
  "alternatives": [{"task_id": "T-m", "reason": "..."}, {"decision_id": "D-n", "reason": "..."}],
  "project_status": "active | paused | blocked | completed | archived"
}
```

The recommended next is always a task. Each alternative names one task (`task_id`) or one decision to settle (`decision_id`). `current_feature` is required when `mode` is `mid_feature`. Pass the `revision` from `hopback state get` as `--expect-revision`. If someone else has changed the state since you read it, the write is refused: read it again and retry.

## Parking (when the developer types /park or asks to park)

1. Update the status of the tasks and feedback you worked on.
2. Record any decisions not yet recorded.
3. Run `hopback state set` with the new status. Write it like a status email to a busy executive: bottom line first.
4. Write the handoff for the next agent. It must contain these sections (any heading level; a section may just say "none"):
   - `## Objective`
   - `## Done`
   - `## Stopped at`
   - `## Unfinished`
   - `## Gotchas`
   - `## Next step`
5. Run `hopback session park --handoff-file <file>`.

If `session park` refuses, fix what it lists and run it again. If you can't complete it, tell the developer plainly that parking failed. Never say the session is parked unless that command succeeded.

## The concierge

A concierge session is for planning and doesn't change project code. It reviews the backlog with the developer, reorders and updates it, records decisions, and records what to build next with `hopback next set`. If an open decision or a brainstorm should come first, list its decision as an alternative (`--alt "D-n: reason"`); a brainstorm with no decision yet can be recorded as one. Use `hopback batch` for bulk changes. Every concierge starts fresh, so write down anything worth keeping as it happens.
