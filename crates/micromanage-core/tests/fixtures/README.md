# Fixture transcripts

Synthetic Claude Code transcripts in the 2.1.x shape, laid out as a fake `CLAUDE_CONFIG_DIR` (`claude/projects/<slug>/...`). Everything is invented. Regenerate with:

```
python -I scripts/gen_fixtures.py
```

The generator is deterministic, and `tests/fixtures_smoke.rs` checks that its output matches the committed files. Never edit the JSONL by hand. Change the generator and regenerate.

## What each session covers

| Project | Session | Covers |
|---|---|---|
| `-work-alpha` | `s-orchestrator` | Read and Grep before spawning; foreground `Agent` (`code-reviewer`) and older `Task` (`test-writer`) in one response; responses split across lines with repeated usage, one whose output grows (7 then 300); parallel subagents; thinking present, missing (`m2`) and 0; a Bash call the user approved after 20 s (`permissionDecision.source` = `user_temporary`); the child re-reads `parser.rs` (rediscovery); both children read `lexer.rs` (sibling overlap); the parent reads `lexer.rs` after the handbacks (repeated work); `pickedEffortModel` differs from the model used; metadata lines (`custom-title`, `api-request`, `last-prompt`) |
| `-work-alpha` | `s-background` | `run_in_background` spawn (`isAsync: true`); the parent ends its turn and a `<task-notification>` wakes it; the child calls `SubagentHandback`, gets a coordinator message, works again and hands back again |
| `-work-alpha` | `s-solo` | No subagents; a second human turn after 60 s |
| `-work-alpha` | `s-respawn` | `code-reviewer` spawned twice with the same description and prompt |
| `-work-alpha` | `s-nested` | The child (`planner`) spawns a grandchild (`researcher`, `spawnDepth` 2) |
| `-work-alpha` | `s-unfinished` | A background subagent with `finished: false` |
| `-work-alpha` | `s-unknown-format` | The subagent file is version `9.0.0` and its last assistant line has `token_usage` instead of `usage` |
| `-work-alpha` | `s-truncated` | The last line is cut in half |
| `-work-alpha` | `s-orphan` | A subagent whose `toolUseId` matches no call in the parent |
| `-work-alpha` | `s-resumed` | Starts with copies of the first two assistant messages of `s-solo` (same `message.id`) |
| `-work-alpha--claude-worktrees-feature-x` | `s-worktree` | Worktree project slug and branch `feature-x`, one subagent |

## Expected numbers

Tokens are deduped by `message.id` with the last line's usage. "Per line" is the wrong answer you get by adding every line's usage.

| Session | Subagents | Messages | Tokens | Per line | Input | Cache read | Cache write | Output | Thinking |
|---|---|---|---|---|---|---|---|---|---|
| `s-orchestrator` | 2 | 12 | 23,644 | 30,016 | 54 | 17,100 | 4,900 | 1,590 | 330, 1 response without a count |
| `s-background` | 1 | 11 | 15,901 | 15,901 | 42 | 12,750 | 2,700 | 409 | 60 |
| `s-solo` | 0 | 3 | 3,904 | 3,904 | 24 | 2,500 | 1,200 | 180 | 40 |
| `s-respawn` | 2 | 5 | 4,931 | 4,931 | 21 | 2,100 | 2,600 | 210 | 40 |
| `s-nested` | 2 | 6 | 4,880 | 4,880 | 20 | 2,400 | 2,200 | 260 | 45 |
| `s-unfinished` | 1 | 3 | 2,503 | 2,503 | 13 | 900 | 1,500 | 90 | 15 |
| `s-orphan` | 1 | 2 | 936 | 936 | 6 | 0 | 900 | 30 | 0 |
| `s-resumed` | 0 | 3 | 1,339 once the 2 copied messages are excluded (3,925 with them) | | | | | | |
| `s-worktree` | 1 | 3 | 2,833 | 2,833 | 13 | 1,000 | 1,700 | 120 | 25 |
| `s-unknown-format` | 1 | | unparsed (version 9.0.0) | | | | | | |
| `s-truncated` | 0 | | unparsed (line 3 is not valid JSON) | | | | | | |

Tool calls in `s-orchestrator`: Read 5, Grep 1, Agent 1, Task 1, Bash 1, Write 1. Across all parsed sessions, `tool:Read` matches 7 calls. The copy of `s-solo`'s Read in `s-resumed` is not counted again.

Expected flags in `s-orchestrator`: rediscovery (code-reviewer reads `parser.rs`), sibling overlap (both children read `lexer.rs`), repeated work (the parent reads `lexer.rs` after the handbacks). `s-respawn` has one repeated-work flag for the second `code-reviewer` spawn.

## Recorded requests in `claude/lifetime/projects/-work-beta`

| Session | Steps | What it pins |
|---|---|---|
| `l-short` | `a1`: Read and Grep in one response, written as assistant, result, assistant, result. `a2`: text only, after the user sends `continue`. `a3`: after a second `continue`. | A blob for the first prompt, with a reminder text block before the user's text. Two results merged into one user message. An interleaved response. The same text twice. |
| `l-cache` | `c1` to `c5`, each with one Read | `c2` and `c3` read exactly what the step before them ended at. `c4` has a new shape and reads 0. `c5` reads a number that matches no earlier step. |
| `l-leave` | `d1` to `d6`, each with one Read | `d4`'s request keeps 1 message and drops the rest, with no compaction. A `compact_boundary` line sits before `d6`, whose request has no base and starts from a summary message. |
| `l-gaps` | `g1` to `g5` | `g2` has no `requestRef`. `g3` names a request that does not exist. `g4`'s tail has a hash that resolves to nothing. `g5` is recorded, with `g1`'s request as its base. |
| `l-parent` | One Agent call to a `reviewer` subagent with 2 steps | A request chain in a subagent file |
| `l-refs` | `f1` to `f5`: Read, an MCP report, Edit, then two replies | A text result and a JSON result whose values the agent writes again later. An edit confirmation with nothing new. A compaction before `f5`, after which `RATE_MAX` comes back in a summary and `4096` does not. |
