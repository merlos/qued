# Qued

A Rust terminal Markdown/text editor with a side-by-side or stacked chat pane
and VS Code-style inline Keep/Undo review of assistant edits.

**Website and documentation:** <https://qued.merlos.org/>

<p align="center">
  <picture>
    <source srcset="artifacts/video/qued-agent-workflow.webp" type="image/webp">
    <img src="artifacts/video/qued-agent-workflow.gif" alt="Qued live Agent workflow: enter a prompt, watch the response, and review the resulting inline diff" width="960">
  </picture>
</p>

<details>
<summary>Screenshots: editing, Git, and live Agent review</summary>

![Qued Markdown editor and file explorer](artifacts/video/qued-editor.png)
![Qued complete-file Git diff](artifacts/video/qued-git-diff.png)
![Qued live Agent response and inline edit review](artifacts/video/qued-agent-review.png)

</details>

**Early prototype:** offline mock mode is the default. Live AI uses
[`genai`](https://github.com/jeremychone/rust-genai), a multi-provider Rust library
supporting OpenAI, Anthropic, Gemini, Ollama, OpenRouter, Groq, and more.
Live requests send chat history, explicitly attached text, and approved file/web-tool
results to the selected provider. **Live Agent edits apply and save automatically
before review.** Keep confirms them; Undo reverts and saves them. Chat mode is read-only.

## Run

### Download a binary

Unsigned binaries are published on the repository's
[GitHub Releases](https://github.com/merlos/qued/releases) page for:

- Windows x86-64 (`.zip`)
- Linux x86-64, statically linked (`.tar.gz`)
- Linux ARM64/AArch64, statically linked (`.tar.gz`)
- macOS Intel x86-64 (`.tar.gz`)
- macOS Apple Silicon arm64 (`.tar.gz`)

Download the archive for your platform, verify it against `SHA256SUMS` (or its
adjacent `.sha256` file), extract it, and run `qued` from a terminal. On
Windows, run `qued.exe` from PowerShell or Command Prompt. The first unsigned
release may trigger Windows SmartScreen or macOS Gatekeeper; inspect the checksum
and release source before choosing to run it. Code signing and notarization are
planned, not currently provided.

On macOS, an unsigned downloaded binary may need explicit approval in **System
Settings → Privacy & Security**. Do not bypass security warnings for a binary whose
checksum and release source you have not verified.

### Install from the caur repository

On Arch Linux, published Qued packages are available from the caur repository at
<https://caur-repo.merlos.org>. Repository setup instructions and the signing key
must be obtained from that repository so you can verify the current key fingerprint
before trusting it.

Do not add the repository or install packages by bypassing package signatures. After
using the repository's generated instructions to configure pacman and verify the
signing key:

```sh
sudo pacman -Sy
sudo pacman -S qued
```

Use the package on x86-64 or ARM64 systems only where the repository publishes a
matching binary. Package availability and the repository database name may differ
between architectures while caur's ARM64 support is being rolled out.

### Build from source

Install a current stable Rust toolchain and a C/C++ build toolchain (for the
bundled Tree-sitter grammars), then:

```sh
cargo run -- path/to/document.md
```

Omit the path to start an unnamed document. A missing filename creates a new
document if its parent directory exists. To install the binary:

```sh
cargo install --path .
qued document.md
```

An interactive terminal is required. `cargo run -- --check` checks startup without
entering the UI. `qued --help` shows CLI options.

## Quick start

- On a pristine first launch, the agent panel is focused and Planner starts in
  Agent mode. Later launches restore your saved agent and mode selection.
- Type in the editor; use Shift+arrows or **Ctrl+Space** then arrows to select.
  While selecting, Up/Down extends to logical line boundaries.
  **Ctrl+B** bolds selected text; **Ctrl+K** italicizes it using Markdown markers.
- **Tab** switches panes. **Ctrl+S** saves; **Ctrl+Q** exits safely.
- **Ctrl+Tab / Ctrl+Shift+Tab** selects the next/previous document tab; **Ctrl+PageDown / Ctrl+PageUp** are portable fallbacks. **Alt+1–Alt+8** selects a numbered tab, **Alt+9** the last tab, and **Alt+0** the previously active tab. **Ctrl+W** closes the current tab with confirmation when needed. Click a tab title to select it, **×** to close it, or **+** to create a new unnamed tab. `/tab close [number]` provides a command fallback.
- In chat, **Enter** submits and **Ctrl+J** inserts a newline. Shift+Enter also
  works if your terminal reports it distinctly.
- **Ctrl+A / Ctrl+E** move to line start/end. Without an editor selection,
  **Ctrl+K** deletes to line end, or removes an already-empty line. In the chat
  prompt, Ctrl+K deletes to line end but always preserves the newline.
- Select prompt text with **Shift+arrows** or mouse dragging; **Ctrl+C/X/V** copies,
  cuts, and pastes with the default profile. Drag agent reply text to select and
  copy it; replies stay read-only. **Ctrl+Shift+A** selects the whole prompt or clicked message.
- `/agents` opens a picker: use arrows/Enter or click an agent; Escape cancels.
- **Shift+Tab** cycles agent/mode pairs from either pane, visiting Chat then Agent
  before advancing to the next agent. Additional agents join automatically;
  **Ctrl+G** cycles only the current agent's mode.
- Files is visible by default; later launches remember your hide/show choices.
  **Ctrl+\\** toggles the launch-directory sidebar; **Ctrl+Shift+E** shows and focuses
  it. `/files` shows it, and `/files refresh` refreshes folders/Git status.
- Files spans the full terminal height. Click **`«`** at its top-right or **`»`**
  at Bot's top-left to collapse a pane into a padded three-column rail; the reverse arrow
  expands it. **Ctrl+Shift+B** or `/bot` toggles Bot, preserving its draft,
  history, and running response. Each tab shows its own agent-status symbol;
  collapsed Bot shows the current tab's status at the bottom of its rail, above
  the full-width document status and messages. Arrow backgrounds match their panes.
  Leaving a tab after viewing its completed response resets its Done badge to Idle.
  Narrow terminals retain the stacked editor/Bot layout.
- The sidebar has a mouse-resizable divider, open-file accent styling, and Git badges for added, modified, deleted, renamed, untracked, and unresolved files. Unsaved buffer state is not shown in the tree.
- **Ctrl+Shift+G** or `/git` selects the sidebar's **Git** tab: staged/unstaged
  lists, read-only diffs, file/selection staging, and a multiline commit composer.
  **F6** cycles sidebar focus areas; **Space** stages/unstages and **Ctrl+Enter**
  commits only from the composer. The bottom branch menu and **↓ / ↑ / ⟳**
  controls provide branch switching/creation, pull, push/publish, and explicit
  fetch → fast-forward-only pull → push sync. No automatic staging, saving,
  fetching, stashing, or force push. See [Git source control](docs/user-guide.md#git-source-control).
  Diffs show complete files with line numbers and changed-word highlights:
  Auto chooses inline or wide Before/After panes. **`v`** or the clickable **`▤`**
  label switches views; **`n` / `p`** jumps between changes.
  Unchanged lines keep syntax colors, including Markdown source and code fences;
  added/deleted lines retain their diff colors and word highlights.
  Each file/version opens a persistent **`filename (diff)`** tab. The commit
  composer wraps and grows with text; committing with nothing staged asks for
  confirmation to **save open repository files, stage all, and commit**.
- Expand folders inline with **Right**, collapse/select parent with **Left**, and
  open files with **Enter** or double-click. Select multiple entries with
  **Shift+arrows**, **Ctrl+Space**, **Ctrl+click**, or **Shift+click**.
- With sidebar focus, **Ctrl+C/X/V** copies/cuts/pastes files, **Ctrl+D** duplicates,
  **F2** renames, **Delete** asks before permanent deletion, **Ctrl+Shift+N** creates
  a folder, and **F5** refreshes. **Right-click** or **Shift+F10** opens file actions,
  including New File. See [file management](docs/user-guide.md#files) for safety
  guards and limitations.
- `/open "a file.md"` opens/creates a document.
- `/save` or **Ctrl+S** opens a filename popup for an unnamed document. If a saved file changes on disk, save prompts for **Yes / No / Save as**; Enter or `y` overwrites, `n` or Escape cancels, and `s` chooses another filename;
  `/save "draft.md"` supplies the path directly.
- Select text in the editor, switch to chat, and use `/attach` to pin a snapshot.
- Use `/mode chat` for read-only discussion or `/mode agent` for full-document edits
  that apply and save before review. Unnamed documents use a private temporary file;
  Ctrl+S chooses the real filename, which subsequent edits use.
- `/demo` creates a deterministic uppercase proposal, not an AI response.
- **Alt+[ / Alt+]** navigates agent changes; **Ctrl+Enter** keeps one and
  **Ctrl+Backspace** undoes one in terminals with enhanced-keyboard support.
  `/changes keep` and `/changes undo` are portable alternatives. Use `keep-all`
  or `undo-all` for all pending edits. **Ctrl+Z** is ordinary unsaved editor undo.
- `/changes collapse` shows three context lines; `/changes expand` restores full context.
- During live review, moving the cursor into a change highlights and selects it.
  Click a block's Keep/Undo shortcut label to act directly on that block.
- `/rewrite "replacement text"` previews a replacement for selection/context,
  or the whole document when neither is present.
- `/help` lists commands; `/keys` shows the current editing bindings;
  `/version` displays the running Qued version.

## Current features

- UTF-8 text editing, grapheme-aware selection, mouse selection and wheel scrolling.
- Borderless lighter editor/prompt panels and submitted messages; standard-background
  agent replies with model footers, and an agent/mode/model label inside the prompt.
  Filename and dirty marker precede cursor position in the bottom status line.
- Distinct You/agent label colors, matching prompt agent color, and source-preserving
  Markdown highlighting in bot replies; activity spinners smoothly cycle rainbow colors.
- Undo/redo, shared internal copy/cut/paste in editor and prompt, selectable/copyable
  agent replies, terminal bracketed paste.
- Basic source-preserving Markdown/frontmatter colors.
- Background Tree-sitter highlighting for 25 language modes, including Rust, Python,
  JavaScript/TypeScript, C/C++, and Markdown fenced code. Colors track manual and
  agent edits; `/language` provides per-tab overrides. See the
  [full language list and limits](docs/user-guide.md#programming-language-highlighting).
- Wide/narrow layouts, status messages, file explorer, search/replace commands.
- Word-boundary soft wrapping in the editor, prompt, chat, and wrapping UI text;
  overlong words split safely without changing the source.
- Per-request provider token counts and output tk/s; running token totals, document
  word/character counts, and UTF-8 size in the bottom bar.
- Mocha/daylight themes, VS Code-style and Emacs-style editing presets.
- YAML configuration and custom Markdown agent definitions.
- Built-in agents in individual [Markdown files under `assets/agents/`](assets/agents/), embedded when compiled.
- Mode-aware Planner/Reviewer guidance and SEO-aware Blogger prompts with schema-aware
  draft frontmatter guidance; generated content still requires inspection.
- Attached context snapshots, stale-edit checks, and manual-edit protection during review.
- Temporary-file saves, newline preservation, and disk-change checks at save time.
- Live streaming, cancellation, model switching, and conversation compaction.
- Read/list tools with once/session/exact-path persistent permission choices.
- Permission-gated `webfetch` for public HTTP(S) text/HTML, with exact-URL grants.
- Agent question popups with suggested/custom answers, back/next navigation, and
  editable batch summaries that require confirmation before sending.
- Private recovery checkpoints with a keyboard/mouse restore picker and opt-in saved sessions.

## Enable live AI

Run `/connect`, choose OpenAI, Anthropic, Gemini, OpenRouter, or a custom
OpenAI-compatible endpoint, and choose where Qued should resolve the API key.
Keys can remain in an environment variable or—with an explicit plaintext warning—be
saved in private `credentials.yaml`. Qued then
discovers account models where the provider supports it and opens `/models`.

You can still select or enter a model directly, for example
`/models openai::gpt-4o-mini`.
For local Ollama, use `/models ollama::llama3.2` (the model must be installed).
Use a model available to your account; tool/stream support varies by model.

Chat mode answers without changing files. In Agent mode the model stages targeted
edit batches, or ordered document chunks for a complete rewrite, and explicitly
finalizes them; selections remain important
context rather than edit boundaries. On successful completion, Qued validates
the snapshot, applies one undoable edit, and saves the **whole file, including any
existing unsaved text**. External disk changes or save failures prevent application.
The editable unified diff shows red removals, green additions, line numbers, and
word highlights. Keep saves the current text, including your manual adjustments,
and clears review state; Undo saves a targeted reversal. Manual
edits touching a pending change protect it from review Undo; unrelated edits remain
reviewable. Ordinary typing is not auto-saved until Ctrl+S or Keep during review.
Output budgets default to 8,192 tokens per generation and can be configured globally
or per exact model; see [configuration](docs/configuration.md). Truncation or
incomplete finalization discards all staged edits, never applying partial batches.
With recovery enabled, an independent pre-edit checkpoint is retained for `/recover`.
Escape cancels active generation; it does not revert already-saved edits. Use
`/changes undo-all` to revert pending edits. `/demo` and `/rewrite` remain unsaved
offline previews, not live AI edits.

**Review before publishing:** pending live edits are already on disk and can be
read by previewers, sync tools, or other applications. Undo cannot reverse those
external effects.

Unnamed documents stay “[Untitled]” and save to private temporary backing instead
of asking for a filename before an Agent request. Ctrl+S opens Save As; after that,
automatic saves and review Undo use the real file. Temporary backing is cleaned up
when the document closes; recovery checkpoints remain available when enabled.

See [provider setup and privacy](docs/live-ai.md) for authentication, custom
endpoints, permissions, sessions, and recovery details.

## Important limitations

- Copy/cut shortcuts use **Qued's internal clipboard**, not the OS clipboard.
  Your terminal's paste action is supported and never submits pasted newlines.
- One document and one proposal at a time; manual edits safely close stale review.
- Recovery checkpoints
  run approximately once a second after changes; the latest uncheckpointed input
  can still be lost. Saved session history is disabled by default.
- UTF-8 only; files over 8 MiB and files containing NUL bytes are rejected.
- Markdown prose colors remain basic. Programming-language highlighting is limited
  to bundled grammars and buffers up to 1 MiB; larger/unsupported files remain editable.
- Emacs bindings are a familiar subset, not full Emacs/chord emulation.
- Atomic replacement does not guarantee preservation of hard links, ACLs, xattrs,
  or concurrent writes occurring after the final disk check.
- Tool permissions are application-level controls, not an OS-wide sandbox.
- Model discovery depends on provider support; manual model entry remains available.
- Provider-account compatibility and automatic reconnection/retry still need hardening.

## Documentation

- [User guide](docs/user-guide.md)
- [Configuration and custom agents](docs/configuration.md)
- [Live AI, permissions, sessions, and recovery](docs/live-ai.md)
- [Release process](docs/releasing.md)
- [Functional specification and feature status](MASTER.md)
- [Architecture and delivery roadmap](Masterplan.md)
- [Contributor/agent conventions](AGENTS.md)

The website renders the files in `docs/` as its canonical documentation source;
see [`website/README.md`](website/README.md) for local preview and deployment.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build
python3 tests/terminal_smoke.py
```
