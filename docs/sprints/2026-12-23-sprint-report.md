# Sprint report, 2026-12-23

The sprint ran on the branch `claude/zen-sagan-oe7ccv` while the developer was away. Four tasks are done: T-61, T-56, T-57 and T-59. T-24 was checked and is left for your review. Every check passes on Linux: fmt, clippy with `-D warnings`, 434 tests, the dependency check and the smoke run.

## Act on this first: the commits are not pushed

Every push was refused with a 403 ("Claude doesn't have GitHub access to NandavardhanRadhakrishnan/MicroManage"), so these commits exist only in this session's cloud container. The container is reclaimed after a period of inactivity, which would lose them.

To fix it, reconnect GitHub at https://claude.ai/connect-github. If the Claude GitHub App is not installed on the repository, install it from the same page. Then ask this session to push, and it will run `git push -u origin claude/zen-sagan-oe7ccv`.

| Commit | What it does |
|---|---|
| 1ce5911 | T-61: review fixes to T-55 |
| 7625c16 | Hopback: T-61 done, T-56 started |
| 01cc40d | T-56: find each handoff in core, with the `l-handoff` fixture and plan |
| 7089632 | T-56: the handoff view on the Lifetime page |
| 1860869 | T-56: label a long handoff axis by position |
| 67831ab | Hopback: T-56 done, T-57 started |
| 89902f4 | T-57: delegation flags on Lifetime, inspector removed |
| b86e964 | Hopback: T-57 done, T-59 started |
| 0feafc3 | T-59: tool output summaries in the background |
| (next) | Hopback: T-59 done, and this report |

## What was built

**T-61, review of T-55.** `item_text` now says when a transcript has changed since the page was loaded (`life.item_changed`), handles results that hold only images, and clamps a mark that crosses the 2,000-character cut. The sources for shares are built once with a set instead of on every lookup.

**T-56, the handoff view.** Core finds each brief, follow-up and handback between a child and its parent (`handoff.rs`). It pairs them by order and checks the pairing by text. For each handoff it lists the values shared between the message and the sender's context, and the calls the receiver made again. The Lifetime page opens the view from a step card's Handoff section, or with B for the brief. It shows the sender's context, the receiver's row for the message, dashed hint curves, orange found-again curves, and tooltips that say where each value is.

**T-57, flags on Lifetime.** `page_flags.rs` places each delegation flag at the step of the agent's own call. The header has a flag stepper ("3 flags", or "◂ Flag 2 of 3 ▸"), and `[` `]` step through the flags. The flag bar names the kind, both calls and their agents, and the rule's sentence. View both calls shows the two calls in the side panel. A flagged call has a chip in the step card. Findings' "Open the flagged call" opens the agent's Lifetime page at that flag. `inspector.rs`, `Page::Inspector` and ten unused strings are removed.

**T-59, tool output summaries.** After each snapshot, a pass on its own thread writes one summary per tool output to three new tables. Each summary is read from the agent's Lifetime, so it cannot disagree with the Lifetime page. Files are redone when their size, modification time or `RULE_VERSION` changes, and removed when they leave the index. On 4,650 copied fixture files, indexed startup was unchanged: the median was 107–110 ms with full tables and 107–122 ms with empty ones. The details for T-58 and T-60 are in "As built (T-59)" in `docs/superpowers/specs/2026-12-23-lifetime-design.md`.

**T-24, checked and left open.** The app has no sign-off screen any more (D-17), so this layout bug cannot occur. T-24 carries a review flag from that architecture change, and Hopback leaves flagged tasks to you, so I did not cancel it. I recommend cancelling it.

## Decisions I guessed for you

Each was a choice you would normally make. Reverse any of them and I will change the code.

**Process**

1. D-32: Claude Code implemented the sprint tasks in this session, although their descriptions say to implement with Codex. Codex is not available here.
2. I stopped before T-58, because it is a design round that needs your approval. T-60 depends on T-58. T-40 is too underspecified to build, and T-42 is still an idea.

**T-56, the handoff view** (all ten are in `docs/superpowers/plans/2026-12-23-lifetime-handoff.md`)

3. The view is a mode of the Lifetime page that takes the place of the items and side panel. It is not a separate page.
4. The sender's items are the context of the step that sent the message. When that step was not recorded, no hint curves are drawn, and a notice says why.
5. Found again counts the receiver's calls from the message's arrival until the next handoff between the same two agents.
6. Curves are not hover targets, because GPUI does not hit-test paths. Rows, values and Found again entries are. `lifetime.md` now says so.
7. "Linked | All" and the sort appear only when the sender sent after step 40. Up to step 40, every item is shown, as in the mockups.
8. A long step axis labels steps 1, 10, 20 and so on by position, and right-aligns the last label so it is not clipped.

**T-57, flags on Lifetime**

9. A flag belongs to every agent that made one of its two calls, and also to the agent that one of the calls spawned, at step 1. This is wider than the inspector's filter, which showed a flag only on one agent.
10. Flags are sorted by step. Pressing `]` with no flag selected starts at the first, and `[` starts at the last.
11. Esc closes, in order: the handoff view, the line pane, the selected item, then the selected flag.
12. The flag bar keeps the inspector's time-based sentence instead of the design's step-based one, because the other agent's steps are not loaded on this page.
13. View both calls stacks the two calls vertically in the side panel, earlier call first.
14. The Findings button reads "Open the flagged call", and the page title comes from the session's first user message when the link gives none.
15. The inspector's "waiting on coordinator" fact was not moved, because the spec's list of what Lifetime must take over does not include it. The run timeline still shows waiting time.

**T-59, tool output summaries**

16. Progress counts transcript files, not outputs, because a file's output count is unknown until the file is read. The view should say "N of M transcripts summarised".
17. A file that cannot be read is stored with its error and counted as done and failed. It is not retried until it changes.
18. "Low priority" means one thread that rests as long as each file took, so it uses at most half of one core. Lowering the OS thread priority would need a new dependency, so I did not.
19. The summary tables survive a schema version change, because each file is checked on its own.
20. MCP tools are kept apart by their full name, as the spec says.

## Proposals I did not add to the backlog

Hopback asks before recording an agent's own ideas, so these are here for you to accept or drop.

- **Core still holds sign-off state.** `SessionStatus::AwaitingSignOff`, `Index::awaiting_signoff`, `mark_finished`, `unmark_finished` and the `signoff` table remain, although D-17 removed the screen. They could be removed in one task.
- **Sign-off rows are still in the docs.** The keys table in `docs/design/interactions.md` lists "Space | Select, or expand | Sign-off, search" and "F, O | Mark finished, open anyway". `docs/design/widgets.md` has "01 Awaiting sign-off", and the screens table in `docs/design/README.md` has an "Awaiting sign-off" row.
- **`item_text` reads the transcript on the UI thread** when an item opens. A large file could stall a frame, so the read could move to a background task.

## Limits of the checks

- Only Linux was built and tested. CI also runs Windows and macOS, and it has not run, because nothing was pushed.
- Visual checks used Xvfb screenshots of the fixtures, not a real display. They covered the brief, a handback, a step card link, B from the parent, the row, value and found-again hovers, Esc, a 51-step parent with Linked and All, the flag bar at Flag 1 and Flag 3 of 3, the flag chips, opening at a flag, and View both calls.
- Startup was measured on copies of the fixtures, not on real transcripts. Real files are larger, so the pass will take longer on them, but startup does not read its tables.

## Environment and tooling

- The container got rustup stable (rustc 1.100.1), the CI's apt packages, xdotool and ImageMagick. These changes stay in the container and are not committed.
- Hopback has no binary here, so a script wrote its JSON in the same format. It briefly recorded T-56 as "done" instead of "completed", and the T-57 record corrected that. Revision 101 also had to be restored by hand after a write with the wrong keys.
- A temporary start-up patch for screenshots and a temporary timing example were used and are not committed. `grep -rn "MM_" crates/` finds nothing.

## Next

T-58 is recommended next: a short design round for the Tool outputs view, which needs your approval. T-60 builds the view after that.
