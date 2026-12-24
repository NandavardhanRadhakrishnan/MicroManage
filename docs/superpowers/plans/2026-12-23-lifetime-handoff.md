# Lifetime page: the handoff view, implementation plan

> Written and built by Claude Code in the sprint of 2026-12-23 (D-32), while the developer was away. Decisions below that the spec leaves open were taken without asking and are listed in the sprint report.

**Goal:** Clicking a brief, a follow-up or a handback shows the sender's context next to the receiver's lifetime, with dashed links for values in the message and solid links for calls the receiver made again.

**Spec:** `docs/superpowers/specs/2026-12-23-lifetime-design.md`, "Handoff links". Design: `docs/design/lifetime.md`, "Handoff view", images `11`, `11b`, `11c` and `11d`.

**Covers:** T-56 only. Flags on the page and removing the inspector are T-57.

## Decisions made here

1. **The view is a mode of the Lifetime page.** It takes the place of the items and the side panel, under the same header. Esc closes it. The tabs are the handoffs between the child and its parent, in order of arrival.
2. **The message is the text the receiver got:** the child's first user message, a coordinator message, a task notification, or the `Agent` call's result for a foreground child.
3. **Pairing is by order, and checked by text.** The n-th follow-up pairs with the parent's n-th `SendMessage` to that agent, and only if the follow-up contains that call's message. Each `SubagentHandback` first pairs with the first message after it, not yet taken, whose origin is `peer` and whose `origin.handbackReportText` is the call's `message`, exactly or when trimmed. Otherwise it pairs with the first reply after it that the parent got from that agent and that no earlier call took. The replies are its task notifications and, for a foreground child, the `Agent` call's result. A child whose `Agent` result has `isAsync: true` is a background child, even when the call did not ask for that. A call with no reply left is still a handback: its arrival is unknown, and its text is the call's `message`. A finished background child with no `SubagentHandback` hands back once, from its last step. A foreground child with none hands back once, with the `Agent` call's result. A pair that cannot be made leaves the step unknown rather than guessing.
4. **The sender's items are the context of the step that sent the message,** that is, what the request for that step held. If that step was not recorded, the sender side lists the transcript's rows up to that step and draws no dashed links, and a notice says why. Found-again links still work, because they come from the calls.
5. **A sender's tool result also holds its call's input,** so a Read row holds the path it read. The place is then "in the call at step N".
6. **Found again counts the receiver's calls from the message's arrival until the next handoff between the same two agents arrives.** The sender's call must have had its result before the message was sent. Each receiver call links to the sender's newest call with the same key, and says how many times the sender made it.
7. **The flag shown is a detector's flag on that exact pair of calls:** Rediscovery or Repeated work. Otherwise "Same call". The detectors do not change.
8. **Lines are not hovered.** Curves are not hit-tested in GPUI. Hovering a sender row or a value in the message lights its lines and dims the rest, and the row's tooltip says what hovering a line would. Hovering a "Found again" entry lights its orange line.
9. **"Linked | All" shows when the sender sent after step 40,** with Linked first. Up to 40 steps, every item is shown, as in images 11 to 11c.
10. **Folds, item counts and characters come from core.** The app sums nothing.

## Core: `handoff.rs`

```rust
pub enum Which { Brief, FollowUp(usize), Handback(usize) }
pub struct Handoff { which, sender, receiver, at: LineRef, sent: Option<usize>, arrived: Option<usize> }
/// From the indexed session only: no file is read.
pub fn handoffs(session: &Session, child: usize) -> Vec<Handoff>;
/// Reads both agents' files again.
pub fn load(session: &Session, h: &Handoff) -> io::Result<HandoffView>;
```

A request copies the brief and each follow-up with one line break added at the end, so the receiver's message item matches the transcript's text with or without it.

`HandoffView` has both pages, the message text and size, the receiver's row for it, the sender's rows in the context, the shared values (where each is in the message, the sender rows that hold it, newest first, and the receiver steps that named it in a call), and the found-again calls. `sender_rows(all, order)` gives rows and fold rows.

Fixtures: `l-handoff` (a parent and a background reviewer, recorded requests, brief, follow-up, two handbacks, two rediscoveries and one repeated call) and `l-foreground` (a foreground child whose brief has the line break, whose first handback arrives as the `Agent` call's result and the second as a task notification, and whose third never arrives).

### As built: fixes after real runs (2026-12-24)

Real runs with foreground job agents showed two faults. First, no brief or follow-up was found as the receiver's message item, because of the added line break, so no hint curves were drawn. Second, the first handback was dropped or paired with the wrong notification, because only task notifications were counted; a foreground child's first handback arrives as the `Agent` call's result. `examples/handoff_check.rs` prints, for every subagent, the counts and character kinds that showed both, and no transcript text.

A second run showed that most handbacks still had no arrival. Those agents' `Agent` results had `isAsync: true` though the calls set no `run_in_background`, so the result only said the agent started. Each handback reached the parent as a `user` line with `isMeta: true` and `origin.kind: "peer"`. Its `message.content` and `origin.body` hold text Claude Code adds and then the report, and `origin.handbackReportText` holds the report alone. Core keeps that field as `Origin::Peer { report }` (schema version 8), pairs by it, names the row "Handback from …", and shows the report without the wrapper. `handoff_check` now prints where each handback's text is found in the parent's file. The `l-peer` fixture has two such handbacks with synthetic wrapper text and one unrelated peer message between them.

### As built: lines from a value's source to its use (2026-12-24)

The developer asked for lines that show where a message's values are used, not lines into the message itself. Every tab now draws one kind of line, solid blue, "Passed on and used". It runs from a sender item that held a value (its two newest holders) to each receiver row whose call named that value, until the next message from the same agent. That includes the `Agent` prompts that brief other subagents. For a brief, a link the orchestrator got from an MCP call goes to the subagent's step that used it. For a handback, the subagent's tool result that produced a string goes to the orchestrator's call that used it. A value that was held but never used, or used but never held, draws no line, though the panel still lists it with where it was and where it was used. The tags "1 value" and "N values" on both sides count the values with lines, and Linked shows the sender rows with lines.

Core gives `HandoffView::links()` as `Pass { sender_row, receiver_row, value }`, plus `passed_from`, `passed_to` and `passed_count`. `Shared` keeps the receiver rows and call lines in `used_rows` and `used_sources`, and keeps a value the receiver used even if the sender did not hold it. This replaces decision 8's dashed lines into the message.

## App: `lifetime_handoff.rs`

- Step cards: "Brief from orchestrator step 5", "Follow-up from …", "Handback 1 to …" in the child; "Handback 1 from …" in the parent. B opens the brief.
- Clicking a `SubagentHandback` call in the step card opens its handback in the view, not the call panel.
- A handback that never arrived reads "Handback 3 to orchestrator, never arrived" on the child's card, and the receiver column says "Not in orchestrator's transcript" in place of the link.
- The view: tabs and legend; sender column with title, "Open … at step N", Linked | All and the sort when long; receiver column with the message's row marked; connector canvas between them; right panel with the message, its values underlined, Shared values and Found again.

## Checks

`cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `bash scripts/check-deps.sh`, and the app under Xvfb with `l-handoff`, `l-foreground` and a long parent.
