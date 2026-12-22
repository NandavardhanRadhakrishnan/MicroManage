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
