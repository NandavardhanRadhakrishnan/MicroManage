# MicroManage

MicroManage is a desktop app for exploring Claude Code runs, tool calls and
delegations from local transcripts.

## Search

Type a field prefix such as `to` or a value prefix such as `tool:re`.
Suggestions use the selected time range. Click a suggestion or press Tab
to accept it. Use Up and Down to highlight a suggestion. Enter accepts
a highlighted item without searching. With no highlight, Enter runs the
search and keeps the cursor in the field. Esc dismisses suggestions.
After a complete clause, type a space to see `AND` and `OR`.

Use uppercase `AND`, `OR` and `NOT`. A space between clauses means `AND`.
`NOT` applies to the next clause, and `AND` takes precedence over `OR`.
For example, `tool:Read OR tool:Write AND target:main.rs` finds all reads
plus writes whose target contains `main.rs`. Quote an operator like `"OR"`
to search for it as text.

### Fields

Each row is a user message, a tool call (`kind:tool_use`), its result
(`kind:tool_result`) or an API response (`kind:response`).

| Field | Rows | Matches |
|---|---|---|
| `agent_type`, `project`, `session`, `branch`, `version` | all | whole value |
| `kind`, `origin`, `model`, `tool` | where present | whole value |
| `target`, `text` | calls, results; messages, responses | substring, any case |
| `is_error` (`true`, `false`), `permission` (`user`, `config`) | calls and their results | whole value |
| `stop_reason` | responses | whole value |
| `input.<path>` | calls | whole value of a tool input field |
| `duration` | calls and their results | number, call to result |
| `result_chars` | calls and their results | number |
| `usage.input`, `usage.output`, `usage.cache_read`, `usage.cache_write`, `usage.thinking` | responses | number, counted once per message |

A bare word matches `text` or `target` as a substring.

### Wildcards and exact values

`*` matches any run of characters and makes the value cover the whole field:
`target:*parse*.rs` finds targets containing `parse` that end in `.rs`, and
`tool:mcp__*` finds every MCP tool. `%` and `_` are ordinary characters.
`=` matches the whole value literally, with case and without wildcards:
`target:=**/*.rs`. Values on `target` and `text` ignore case otherwise.

### Numbers

Number fields take `>`, `>=`, `<`, `<=` or an exact number:
`duration:>30s`, `result_chars:>50k`, `usage.output:>=4000`. Durations take
`ms`, `s`, `m` or `h` (milliseconds without a unit). Counts take `k` or `M`.
Type a number field's colon to see the operators.

### Tool input

`input.` followed by a path reads the call's input: `input.command:*cargo*`,
`input.pattern:TODO*`, `input.prompt:*review*`. Use `.name` for keys and
`[0]` for list items, as in `input.edits[0].old_string:*fn*`. Numbers in the
input also compare: `input.timeout:>60000`. `input:*text*` matches the whole
input as JSON. Typing `input.` suggests the keys of the tool named by a
`tool:` clause, or of every tool. Strings longer than 2,000 characters are
indexed only up to that length, so file contents in Write and Edit calls
match only near their start.

### Filter by field

The sidebar counts values in the matches. Click a value to add it to the
query, or Alt-click to exclude it. Each field lists its six most frequent
values; "Show all" lists up to 1,000. Values that responses carry also show
the output tokens of those responses. The list stays sorted by count.

## Install

Choose an archive matching your system and CPU from
[GitHub Releases](https://github.com/NandavardhanRadhakrishnan/MicroManage/releases).
Windows uses ZIP. macOS and Linux use tar.gz. Compare the download's SHA-256
digest with the entry in `SHA256SUMS`, then extract it. Run `micromanage.exe`
on Windows or `./micromanage` on macOS and Linux. Keep the two font license
files with the executable when redistributing it.

The archives contain one native executable with embedded fonts and UI strings.
The builds have no publisher signature or macOS notarization. Linux requires
a graphical session (X11 or Wayland), graphics drivers and system libraries
compatible with the Ubuntu 24.04 build.

## Install with Cargo

Use stable Rust 1.100 or newer and your platform's native build tools
(MSVC on Windows, Xcode command line tools on macOS). On Ubuntu 24.04 install
the build dependencies first.

```sh
sudo apt-get update
sudo apt-get install -y build-essential pkg-config libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libvulkan-dev libx11-xcb-dev libxcb1-dev libfontconfig-dev libasound2-dev
```

For a tagged release, substitute a tag from GitHub Releases for `v0.1.0`.
Cargo builds the app and its local core dependency from the same checkout.

```sh
cargo install --locked --git https://github.com/NandavardhanRadhakrishnan/MicroManage.git --tag v0.1.0 micromanage-app
micromanage --version
```

From the root of a local checkout, including before the first release, use
`cargo install --locked --path crates/micromanage-app`.

## Make a release

1. Set the workspace version in `Cargo.toml`, run `cargo test --workspace`,
   and commit the release sources with the updated `Cargo.lock`.
2. Run **Actions → Release → Run workflow** on that revision to build and
   inspect the three native packages without publishing. Each archive name
   includes the Rust host triple. Test the extracted app with `--smoke` on
   a graphical desktop. It should open a window and quit after two frames.
3. Once ready to publish, push a matching stable tag such as `v0.1.0`.
   The workflow checks each installed binary's version against the tag.
   After all three builds succeed it creates a GitHub Release with the
   archives, SHA-256 checksums and generated release notes.

To reproduce the native archive locally, run these commands from the
workspace root with Python 3.9+ available. Output goes to `target/dist`.

```sh
cargo install --locked --path crates/micromanage-app --bin micromanage --root target/install
python scripts/package.py
```
