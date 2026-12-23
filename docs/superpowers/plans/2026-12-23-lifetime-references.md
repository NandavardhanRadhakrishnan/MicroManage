# Lifetime core: visible references, implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Without those skills, do the tasks in order, one at a time, and stop at the end of each for review. Read `CLAUDE.md` first: its hard rules apply here.

**Goal:** Core can say, for every context item of an agent, which of its values the agent wrote again later, at which steps, and on which transcript lines.

**Architecture:** A new `references.rs` holds the value rule, an exact-match finder, and the pass that credits each value to one item. `lifetime::build` runs it last and puts the result on each `Item`. Nothing is stored, so the index and startup do not change (D-25).

**Tech Stack:** Rust 2024, serde_json, Python 3 for fixtures. No new dependency.

**Spec:** `docs/superpowers/specs/2026-12-23-lifetime-design.md`, section "Visible reference"

**Covers:** T-54 only. Drawing references and the opened item are T-55. Handoff links are T-56. Summaries across runs come later and use `RULE_VERSION`.

## Decisions made here

The spec leaves these open. Task 4 adds them to it.

1. **"Already in the context" means in the context when the item arrives.** Once the item that a value belongs to has left, for example at a compaction, the next item to bring the value back owns it. Otherwise a file read again after a compaction would show "nothing new to trace".
2. **A reference counts only while its item is in the context,** from the step it arrived at until the step it left. Steps in between whose request was not recorded still count, because what the agent wrote there is in the transcript. If another item holds the same value and stays after the owner leaves, it does not take the value over.
3. **The JSON rule is for tool results only.** Every other item uses the text rule on each of its texts: text blocks, thinking that has text, and the strings and numbers in tool inputs and tool definitions.
4. **JSON keys are not values, but an item that has a value as a key does contain it.** A later item with the same value is then not the first.
5. **Lines and fields count only if they hold a new value.** "4 of 12 lines" means 12 lines had something to trace, the same way M counts only new values.
6. **Several text blocks in one result are joined with a line break,** both to number the lines and to test for JSON.
7. **A number is compared as `serde_json` prints it,** so `71.40` in a result is `71.4`.
8. **A JSON value with a space needs at least one letter or digit.** Otherwise a row of spaces would be a value.
9. **A run with no recorded step has no references.** Its system prompt and tool definitions are unknown, so nothing can be called new.

One known effect, left as the rule has it: line numbers from 1000 up, which the Read tool prints, have 4 digits and count as values.

## Global Constraints

- No AI calls, no network access. The same input gives the same output.
- `micromanage-core` depends on no UI crate. `bash scripts/check-deps.sh` passes.
- The minimum value length is 4 characters. It is fixed, not a setting.
- Every match keeps the transcript line it was written on.
- Never write "unused", "wasted" or "ignored" in code, comments or UI text. Never add references to Findings.
- Tests use synthetic, committed fixtures and never read the real `~/.claude`. Fixtures come from `scripts/gen_fixtures.py`; never edit the JSONL by hand.
- Before each commit: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
- Work on the branch `lifetime-references`.

## Review Focus

1. **A large JSON result with thousands of values that contain spaces.** Searching each one in each step would take minutes. Task 2 looks each up by one of its runs, and Task 4 measures it.
2. **Text that is not ASCII** beside a value (`é`, an emoji, CJK). Offsets must stay on character boundaries. Tasks 1 and 2.
3. **A result that only looks like JSON,** such as one cut off partway or several objects on separate lines. It falls back to the text rule. Task 1.
4. **The file grew after it was indexed.** Text the agent wrote since then adds no match. Task 3.
5. **The same value in the brief, a call and a result.** Only the first item gets the credit. Task 3.

## Files

| File | Responsibility |
|---|---|
| `crates/micromanage-core/src/references.rs` (new) | The value rule, the finder, the crediting pass, `Trace` |
| `crates/micromanage-core/src/lifetime.rs` | Keeps each item's content while building, and fills `Item::trace` |
| `crates/micromanage-core/src/context.rs` | Keeps the agent's text blocks with their lines |
| `scripts/gen_fixtures.py` | The `l-refs` session |
| `crates/micromanage-core/examples/lifetime_check.rs` | Totals for references |

---

### Task 1: Take values from text and JSON

**Files:**
- Create: `crates/micromanage-core/src/references.rs` with its tests
- Modify: `crates/micromanage-core/src/lib.rs`

**Interfaces:**
- Produces:

```rust
/// Which version of the rule made a result. Raise it when the rule changes, so
/// that stored summaries are redone.
pub const RULE_VERSION: u32 = 1;

/// Trimmed runs of letters, digits and `_ . / \ : -`, as byte ranges, in order.
fn runs(text: &str) -> impl Iterator<Item = Range<usize>>;
/// Whether a trimmed run is a value.
fn is_value(run: &str) -> bool;
/// Each string or number with its field, when `text` is an object or array.
fn json_values(text: &str) -> Option<Vec<(String, String)>>;
```

**Rules the signatures do not show**

- A letter is `char::is_alphabetic`, a digit is `char::is_ascii_digit`. Length is in characters.
- `runs` returns every trimmed run, including short and plain ones. Task 2 needs them.
- `json_values` returns only values that pass: at least 4 characters, and either one of the five marks anywhere in the string, or a space plus a letter or digit.
- A field is the path of keys joined with `.`, with `[]` for each array: `files[].label`. A top-level array starts with `[]`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn values_kept_from_text() {
    for v in ["src/a.rs", "burst_limit", "retryAfter", "4096", "a.rs1", "v2.1", "C:\\work", "12:30", "é_été", "sha256", "node.js"] {
        assert!(is_value(v), "{v}");
    }
    for v in ["abc", "a_b", "412", "words", "timing-safe", "x-forwarded-for", "Notice", "HTTP", "note:this"] {
        assert!(!is_value(v), "{v}");
    }
}

#[test]
fn runs_are_trimmed() {
    let of = |t: &str| runs(t).map(|r| t[r].to_string()).collect::<Vec<_>>();
    assert_eq!(of("See src/a.rs."), ["See", "src/a.rs"]);
    assert_eq!(of("--flag=x_1, (é.txt) 🙂b_2…"), ["flag", "x_1", "é.txt", "b_2"]);
    assert_eq!(of("... -- /"), Vec::<String>::new());
}

#[test]
fn values_kept_from_json() {
    let got = json_values(r#"{"files":[{"label":"Notice period","ok":true},{"label":"name","n":71.4}],"id":412,"pad":"      "}"#).unwrap();
    let want = [("files[].label", "Notice period"), ("files[].n", "71.4")];
    assert_eq!(got, want.map(|(f, v)| (f.to_string(), v.to_string())));
    assert_eq!(json_values(r#"["src/a.rs"]"#).unwrap(), [("[]".to_string(), "src/a.rs".to_string())]);
}

#[test]
fn only_a_whole_object_or_array_is_json() {
    for t in [r#"{"a":"src/a.rs"#, "{\"a\":1}\n{\"a\":2}", "4096", "\"src/a.rs\"", "plain"] {
        assert_eq!(json_values(t), None, "{t}");
    }
}
```

The order of `json_values` must not depend on `preserve_order`. The keys above are already sorted; the pass in Task 3 sorts an item's fields by name.

- [ ] **Step 2: Run** `cargo test -p micromanage-core references`. It fails to compile.
- [ ] **Step 3: Implement the three functions.** Run again: 4 tests pass.
- [ ] **Step 4: Run** `cargo test --workspace references`, which turns `preserve_order` on. They pass there too.
- [ ] **Step 5: Commit** as `Take values from text and JSON by a fixed rule (T-54)`.

---

### Task 2: Find values as whole matches

**Files:**
- Modify: `crates/micromanage-core/src/references.rs` and its tests

**Interfaces:**
- Consumes: `runs`
- Produces:

```rust
/// Every value of one agent, each with a number.
#[derive(Default)]
struct Vocabulary { /* private */ }
impl Vocabulary {
    /// The same text always gets the same number.
    fn add(&mut self, value: &str) -> u32;
    /// The values that appear whole in `text`, each once, in order of first appearance.
    fn find(&self, text: &str) -> Vec<u32>;
}
```

**Rules the signatures do not show**

- An occurrence is whole when no trimmed run of `text` crosses its start or its end. So `Notice period` is in `The Notice period.` but not in `Notice period_2`.
- A value that is exactly one trimmed run is looked up by hash.
- Any other value is filed under its longest run (the first one, if several are equal). `find` walks the runs of `text`, and for each run that has values filed under it compares the text around it. It never searches for values one by one.

- [ ] **Step 1: Write the failing tests**

| Test | Asserts |
|---|---|
| `a_run_matches_only_itself` | `src/a.rs` is found in `cat src/a.rs, then` and in `(src/a.rs)`, and not in `src/a.rs:12`, `lib/src/a.rs` or `src/a.rs.bak` |
| `a_phrase_matches_whole` | `Notice period` is found in `The Notice period.`, in `"Notice period"` and at both ends of a text, and not in `Notice period_2`, `xNotice period` or `Notice  period` (two spaces) |
| `a_phrase_can_have_marks_at_its_ends` | `(see b_1)` is found in `x (see b_1) y`, and not in `see b_1` |
| `other_alphabets_are_safe` | `été chaud` is found in `🙂été chaud🙂`, and `find` does not panic on `é🙂` with that value filed |
| `each_value_is_found_once` | With `a_11` and `b_11` added in that order, `find("b_11 a_11 b_11")` gives `b_11` then `a_11`, once each |
| `many_phrases_are_filed_by_run` | 20,000 phrases `item <n> done` and a text holding 200 of them: exactly those 200 are found |

- [ ] **Step 2: Run them.** They fail to compile.
- [ ] **Step 3: Implement `Vocabulary`.** Run again. All pass.
- [ ] **Step 4: Commit** as `Find values as whole matches (T-54)`.

---

### Task 3: Credit each value to one item and list its matches

**Files:**
- Modify: `crates/micromanage-core/src/references.rs`, `lifetime.rs`, `context.rs`, and their tests
- Modify: `scripts/gen_fixtures.py`, `crates/micromanage-core/tests/fixtures_smoke.rs`, `crates/micromanage-core/tests/fixtures/README.md`
- Create (generated): `crates/micromanage-core/tests/fixtures/claude/lifetime/projects/-work-beta/l-refs.jsonl`

**Interfaces:**
- Consumes: `Vocabulary`, `runs`, `is_value`, `json_values`
- Produces: `Item::trace: Trace`, and

```rust
/// One item's new values and where the agent wrote them later.
#[derive(Debug, Default, PartialEq)]
pub struct Trace {
    /// Distinct values that were not in the context before, in order of appearance.
    pub values: Vec<NewValue>,
    /// The lines or fields that hold at least one of `values`. Lines are in
    /// order, fields are sorted by name. Empty for the system prompt, the tool
    /// definitions, tool changes and the agent's own output, which are not one text.
    pub parts: Vec<Part>,
}

#[derive(Debug, PartialEq)]
pub struct NewValue {
    pub text: String,
    /// In order of step. One per text block or call that contains it.
    pub matches: Vec<Match>,
}

#[derive(Debug, PartialEq)]
pub struct Match {
    pub step: usize,
    pub written: Written,
    pub at: LineRef,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Written {
    Text,
    /// An index into the step's `tool_uses`.
    Call(usize),
}

#[derive(Debug, PartialEq)]
pub struct Part {
    pub place: Place,
    /// Indices into `Trace::values`.
    pub values: Vec<usize>,
}

#[derive(Debug, PartialEq)]
pub enum Place {
    /// Counted from 1 inside the item's text.
    Line(u32),
    Field(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Outcome {
    /// It had no value that was not already in the context.
    NothingNew,
    NoReference,
    Referenced { last: usize },
}

impl Trace {
    pub fn outcome(&self) -> Outcome;
    /// K of `values.len()`.
    pub fn referenced(&self) -> usize;
    /// K of `parts.len()`.
    pub fn parts_referenced(&self) -> usize;
    /// Every step with a match, once each, in order.
    pub fn steps(&self) -> Vec<usize>;
}
```

Inside the crate:

```rust
// context.rs. The response's own text blocks with their lines, in file order.
impl Requests { pub(crate) fn text_of(&self, message_id: &str) -> &[Block]; }

// references.rs. `texts` has one entry per item.
pub(crate) enum Content<'a> { System(&'a [Value]), Tools(&'a [Value]), Blocks(&'a [Block]) }
pub(crate) fn trace(steps: &[Step], items: &[Item], contents: &[Content], requests: &Requests) -> Vec<Trace>;
```

**The pass**

1. Take each item's values and add them to one `Vocabulary`.
2. Work out what each item contains: `find` over each of its texts, and over its JSON keys.
3. Go through the steps in order. At step `s`:
   1. Items with `left == Some(s)` leave: their contents stop counting as held, and the values they own have no owner.
   2. Items with `first == s` arrive in index order, which is prompt order. A value taken from the item is new if no item in the context holds it. The item owns its new values, and then everything it contains is held.
   3. `find` over each text block and over each string and number in each tool input. Each value found that has an owner gets a match there.
4. The order in step `s` matters: an item in step `s`'s request can be referenced by what the agent wrote at step `s`.

Text blocks on lines after `step.end` are skipped, so a file that grew adds nothing.

**Fixture `l-refs`,** steps `f1` to `f5`. The prompt is `Check src/limits.rs`.

| Step | Writes | Result |
|---|---|---|
| `f1` | Read `{"file_path":"src/limits.rs"}` | Text, 4 lines: `fn burst_limit() {`, `RATE_MAX = 4096`, `plain words here`, `retryAfter src/limits.rs` |
| `f2` | Text `burst_limit uses RATE_MAX.`, then `mcp__ci__report` `{"run":"run_77"}` | JSON: `{"files":[{"label":"Notice period","path":"src/limits.rs"},{"label":"Grace days","path":"src/extra.rs"}],"ok":true,"pct":71.4}` |
| `f3` | Text `The Notice period is 71.45`, then Edit `{"file_path":"src/limits.rs","new_string":"8192","old_string":"4096"}` | `Updated src/limits.rs` |
| `f4` | Text `Done` | A `compact_boundary` line follows. `f5`'s request has no base and starts from the message `Earlier work on RATE_MAX`. |
| `f5` | Text `RATE_MAX and 4096 stay` | none |

- [ ] **Step 1: Raise the file count** in `lifetime_files_are_json` from 6 to 7. It fails.
- [ ] **Step 2: Add the session to the generator** as its own function, and run `python -I scripts/gen_fixtures.py`. `git status` shows `l-refs.jsonl` as the only new or changed fixture. The smoke tests pass. Describe the session in the fixtures README.
- [ ] **Step 3: Write the failing tests** against `l-refs` (steps count from 0, so `f1` is 0)

| Test | Asserts |
|---|---|
| `text_result_is_traced_by_line` | The Read result's values are `burst_limit`, `RATE_MAX`, `4096`, `retryAfter`. Its parts are lines 1, 2 and 4. `referenced()` is 3, `parts_referenced()` is 2, `steps()` is `[1, 2]`, and the outcome is `Referenced { last: 2 }`. |
| `json_result_is_traced_by_field` | The report's values are `Notice period`, `Grace days`, `src/extra.rs` and `71.4`, compared as a set. Its parts are `files[].label`, `files[].path` and `pct`. Only `Notice period` is referenced, at step 2. |
| `a_value_from_the_call_is_not_new` | No result has `src/limits.rs` in its values. The prompt does, with matches at steps 0 and 2. |
| `an_edit_confirmation_has_nothing_new` | The Edit result's outcome is `NothingNew` |
| `no_credit_after_leaving` | `4096` in the Read result has one match, at step 2, and none at step 4 |
| `a_value_that_comes_back_has_a_new_owner` | The `Earlier work` item owns `RATE_MAX`, with a match at step 4 |
| `matches_name_their_lines` | For every match in every item, the transcript line `at` contains the value, and for `Written::Call(i)` equals `tool_uses[i].at.line` |
| `output_is_an_item_too` | `run_77` belongs to the output of step 1, which has no parts |
| `no_reference_is_not_nothing_new` | The output of step 2 owns `71.45` and `8192`, and its outcome is `NoReference` |
| `text_written_after_indexing_adds_nothing` | Index a copy of `l-refs`, then append another line of `msg_f5` with the text `RATE_MAX again`. `load` gives the same `Lifetime` as before. |
| `gaps_still_count` | With `requestRef` removed from `f3`'s lines, step 2 is not recorded, and `4096` in the Read result still has its match at step 2 |
| `older_run_has_no_traces` | `s-solo` still has no items |

- [ ] **Step 4: Run them.** They fail to compile.
- [ ] **Step 5: Implement** `Requests::text_of`, `trace` and `Trace`'s methods. In `build`, keep one `Content` per item while the requests are alive and fill `Item::trace` at the end. Run `cargo test --workspace`. All pass, including `same_input_same_output`.
- [ ] **Step 6: Commit** as `Credit each value to its first item and list its later matches (T-54)`.

---

### Task 4: Measure it, and settle the spec

**Files:**
- Modify: `crates/micromanage-core/examples/lifetime_check.rs`
- Modify: `docs/superpowers/specs/2026-12-23-lifetime-design.md`

- [ ] **Step 1: Extend `lifetime_check`.** It prints totals only, never a value or any transcript text:
  - tool results by outcome, for all of them, those under 1,000 characters and those over 10,000
  - for results over 10,000 characters, the share of their new values that is referenced
  - the time spent in `load`, as before
- [ ] **Step 2: Ask the developer before running it on their own folder.** Run it in release on `main` first and then on this branch, with the same database file.

| Total | Expected |
|---|---|
| Results over 10,000 characters with a visible reference | about 82% |
| Their values that are referenced | about 9% |
| Results under 1,000 characters with nothing new | about 57% |
| Slowest single load | under 1 second |

The three shares come from the spec's sample, and the folder has grown since, so a few points either way are expected. If a share is more than 10 points off, or a load takes over 1 second, stop and report it. Do not adjust the rule to fit.

- [ ] **Step 3: Update the spec.** Add the nine decisions above to "Visible reference", in the spec's own words. If the measured shares differ, give the new ones with their date.
- [ ] **Step 4: Run** the full checks and `bash scripts/check-deps.sh`, then commit as `Check references on a real folder and settle the rule (T-54)`.
