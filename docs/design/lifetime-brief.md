# Design brief: the Lifetime page

MicroManage is a native desktop app for developers who run the same Claude Code agents over and over. It reads Claude Code transcripts and calculates what happened. It already has a design: use the look, tokens and shared parts of the existing MicroManage UI canvas (the Big Board design system).

You are designing one new page, **Lifetime**. This brief says what the page must let someone do and what data exists. **How the page looks and works is yours to decide**, including the layout, the form each kind of data takes, and what is visible first.

## Who it is for

A developer whose agent did something odd, was slow, or carried far more than it needed. They built the agent, its brief and often its tools, so they can change all three. They come here to see what the agent had in front of it at each point, and what it did with it.

## What someone must be able to do

**Within one agent**

1. Follow the agent's steps in order, from its first input to its last output.
2. See what was new to the agent at any step, and open the full prompt it received there.
3. See what was in its context at any step: what each item is, how big it is, when it arrived and when it left.
4. Spot a large item that shows no sign of being used, or was last referenced long before the agent finished.
5. See which parts of a tool's output were referenced later and which were not, and jump to the place that referenced them.
6. See how much of the context was served from cache at each step, and where the cache was lost.

**Between a parent and its subagent**

7. Click the input of a subagent and see what it was handed, against what the parent had in its own context at that moment.
8. See what the parent knew but did not pass on, and what the subagent then had to find again.
9. Follow the handback into the parent, and see what the parent did with it.
10. Move between the two agents' lifetimes without losing their place.

## The delegation inspector moves into this page

The app has a separate delegation inspector today (screen 04). It shows a subagent's brief, its actions and its handback, with flags on specific calls. We want Lifetime to replace it, so everything below needs a home here:

- The brief, and any follow-up messages from the parent.
- The subagent's actions in order.
- One or more handbacks.
- Three flags, each linking two calls that can be viewed together:
  - *Rediscovery:* the subagent repeated a lookup its parent had already finished.
  - *Sibling overlap:* another subagent of the same parent made the same call or touched the same file.
  - *Repeated work:* the parent redid the subagent's call after the handback, or spawned the same agent type again for the same work.
- Stepping through the flags one by one.
- A way back to the agent on the run timeline.

Don't carry over the three columns by default. Keep them only if they are the best answer.

## The data

**Agent.** A name such as `code-reviewer #1`, a model, and a parent unless it is the main agent. Subagents can spawn their own subagents, so one agent can be both a child and a parent.

**Step.** One model response. It has a time, a duration, any text it wrote, zero or more tool calls, and what was added to the context since the step before. Its token counts are exact: input, cache read, cache write, output.

**Context item.** One thing in the agent's context. It is one of: system prompt, tool definitions, brief or user message, follow-up, the agent's own output, tool result, subagent handback, or a note Claude Code added. Each item has:

- a size in **characters**. There is no token count for a single item, so never show one.
- the step it arrived at, and the step it left if the context was compacted.
- the last step with a visible reference to it, if any.
- how many of its distinct values were referenced later, such as 3 of 140. For JSON output this is known by field. For other text it is known by line.

**Cache.** For each step, how far into the context the cache reached, and whether it was cut short compared with the step before.

**Handoff.** The step at which the parent spawned the subagent, the brief, and which of the parent's context items have values that appear in the brief. The same is known for a handback: where it arrived in the parent, and which of its values the parent referenced later.

## Rules

- **"Referenced" is a hint, not proof.** It means a distinctive value from the item appears again later. An agent can use something without quoting it. Say "no visible reference". Never say "unused", "wasted" or "ignored".
- **Exact facts and hints must look different.** Steps, prompts, sizes and tokens are exact. Cache reach is exact unless a step is marked otherwise. References are hints.
- **Show, don't judge.** No scores, no better or worse, and no red and green for good and bad.
- **Every number opens the transcript lines behind it,** using the existing number affordance.
- **No persona and no AI features.** Labels are short and plain.
- The main agent has a lifetime too. It has no parent and no brief, only messages from the user.
- A parent and a subagent take different numbers of steps, so step 5 in one has nothing to do with step 5 in the other. They meet only at the handoff, at follow-ups and at the handback.

## Where it sits

It opens from an agent on the run breakdown (screen 02), and from a flag in Findings, which should land on the flagged call. It is a page within a run, not a new tab.

## Platform

- Native, built in Rust with GPUI and gpui-component. Tables, lists, tabs, split panes and text are ready-made. Anything else is custom-painted, so draw it precisely.
- 1440×900, still usable at 1280×800. Light and dark.
- Dense, and fully usable from the keyboard.
- Every separator between panes can be dragged.
- Details of one transcript line open in the existing line detail pane on the right.

## States to draw

- A short subagent, about 12 steps, with a handoff and a handback.
- That subagent's input opened against its parent.
- A tool result opened to show which parts were referenced.
- The main agent of the same run.
- A long agent with 400 steps and several hundred context items.
- An agent whose cache was lost partway, and one whose context was compacted.
- An older run: steps, brief, actions, handback and flags exist, but the exact prompt, context and cache were not recorded. Say "not recorded" and keep the rest useful.
- An agent that has not finished, so it has no handback.

## Sample data

Invented only. Reuse the existing sample run, "Review the rate-limit middleware change and add the missing tests" in `acme-api`, with `orchestrator`, `code-reviewer`, `test-writer` and `explorer`. Include at least one large JSON result from an invented tool, where only a few fields are referenced later. Numbers must agree between screens. No real people, machines or paths.

## What to deliver

1. If you see two genuinely different ways to do this, show both for the short subagent and its opened input, and say which you prefer and why. Otherwise, show the one.
2. The states above, for your preferred version.
3. A short note covering what the eye should land on first, how someone moves through the page, which parts are custom-painted, and anything in this brief that got in the way of a good design.
