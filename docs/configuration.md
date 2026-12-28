# Configuration

On Linux/macOS, the app reads `$XDG_CONFIG_HOME/qued/config.yaml`, or
`~/.config/qued/config.yaml` when XDG_CONFIG_HOME is unset. On Windows it reads
`%APPDATA%\qued\config.yaml`. It does not create
or modify home-directory configuration automatically.

Only the `qued` directory is used. When upgrading from an earlier application
name, manually move your configuration directory to this location to retain
settings, custom agents, and private credentials. Existing directories are not
migrated or deleted automatically; preserve private file permissions.

```yaml
schema_version: 1
theme: mocha           # mocha or daylight
keybindings: vscode    # vscode, emacs, or a custom profile filename
agent: Planner         # last selected built-in or custom agent
agent_modes:            # remembered chat/agent mode by agent name
  Planner: agent        # pristine-install default
model: mock            # or a genai provider::model identifier
max_output_tokens: 32768 # requested output budget per model generation
model_output_limits: {} # optional exact provider::model overrides
models: [mock]         # suggestions shown by /models
providers: {}          # connections created by /connect
persist_sessions: false
recovery: true
```

Missing fields inherit embedded defaults. Unknown fields, invalid themes, and
unsupported schema versions warn and fall back to safe defaults. A bad binding
profile falls back to vscode. Model, agent, and each agent's Chat/Agent mode are
saved immediately and restored on the next launch; a removed custom agent falls
back to Planner. A pristine environment starts with Planner in Agent mode. After
the user selects a mode, that saved selection is restored as before. Other agents
without a saved mode default to read-only Chat mode.
Remembered interface state—agent, per-agent mode, model, file sidebar visibility/width, and bot pane visibility—is stored separately in `ui-state.json` under the platform state directory (`$XDG_STATE_HOME/qued` or `~/.local/state/qued` on Linux). Both panes are visible by default; saved visibility choices override those defaults. Folder expansion and bot completion status stay in memory for the current run. This is independent of conversation persistence and conversation files. `config.yaml` values remain startup defaults.

Live Agent mode automatically applies and saves completed edits before Keep/Undo
review, including existing unsaved text. There is no approval-before-save option.
Unnamed documents use private temporary backing with normalized cross-platform path
handling until Ctrl+S/Save As chooses a real file; subsequent agent edits save that
file. `recovery: true` also
requires a durable pre-edit snapshot before auto-save and retains it after Keep/exit;
`recovery: false` explicitly disables that safeguard, not automatic saving.
`/theme daylight` changes the theme for the current run only.
Both themes include a lighter surface for the borderless editor, prompt, and
submitted messages; agent replies use the standard background.

Programming-language colors use the active Mocha/daylight semantic palette; no
additional YAML setting or grammar installation is needed. `/language
auto|plain|<name>` changes only the current tab's in-memory language selection.
`/language list` lists names. See [programming-language highlighting](user-guide.md#programming-language-highlighting)
for the bundled languages, filename detection, and size/fallback limits.

## Output budgets

`max_output_tokens` is the requested output-token budget for each provider generation
(including tool arguments), defaulting to 32,768. `model_output_limits` overrides it
for an exact `provider::model` identifier:

```yaml
max_output_tokens: 32768
model_output_limits:
  openai::gpt-4o-mini: 16384
```

Values must be positive integers. Unknown namespaces and unqualified model keys
are rejected; custom provider namespaces must be defined in `providers`. Choose
limits supported by your provider/model—discovery does not supply verified output
capabilities. Unsupported limits can cause provider errors; Qued does not silently
clamp them or retry. Settings are captured when a request starts and apply to Chat,
Agent, and compaction. Changes to YAML take effect after restarting.

Long edits normally use targeted batches or complete-document chunks instead of
regenerating unchanged text in one response. Truncated responses still discard all
staged edits; higher output limits do not remove model/context or byte-size limits.

## Providers and credentials

`/connect` writes non-secret provider metadata to `config.yaml`. A custom
OpenAI-compatible connection can also be configured declaratively:

```yaml
model: company::coder
providers:
  company:
    name: Company Gateway
    protocol: openai_compatible
    base_url: https://llm.example.com/v1/
    credential:
      env: COMPANY_LLM_API_KEY
    models: [coder]
```

Exactly one credential source is required: `env` or `file`. `env`
contains the environment variable's **name**, not its value. For example,
`env: OPENAI_API_KEY` resolves the
current value when a request starts, so key rotation does not require a config edit.

Never place a raw key in `config.yaml`. File references point to an entry in
`credentials.yaml` in the same configuration directory. That fallback is unencrypted plaintext, created
atomically with mode 0600 on Unix; Qued rejects a permissive or symlinked file.
Use `/connect delete <provider-id>` to remove a provider and its file secret.
Environment variables are never modified by Qued.

## Editing bindings

Place overrides in `keybindings/<profile>.yaml` beneath the same configuration
directory. For example, `keybindings/vscode.yaml`:

```yaml
editor:
  ctrl+u: undo
  ctrl+r: redo
  alt+c: copy
  ctrl+x: none
```

Built-in profiles are loaded first, then overrides. A custom profile starts from
the vscode-style bindings. Keys use lower-case names and modifiers in
`ctrl+alt+shift+key` order; printable characters and arrow/home/end/delete/backspace
names are supported by event normalization. Global Ctrl+S, Ctrl+Q and Tab are
reserved and cannot be overridden by editor bindings. Ctrl+W is also reserved for
closing the current tab in both profiles; a YAML `ctrl+w` override is ignored and
omitted from the resolved editor bindings. Ctrl+Shift+B is similarly reserved for
bot-pane visibility; `ctrl+shift+b` overrides are ignored. Multi-key chords and
chat-specific custom binding maps are not implemented.
Ctrl+Shift+E and Ctrl+Shift+G are also reserved for Files/Git; matching YAML
editor overrides are ignored. Sidebar actions are fixed, context-specific bindings
in both profiles, not additional YAML editor actions.

### Global, pane, chat, and tab bindings

| Action | Keybinding | Description |
|---|---|---|
| Switch pane | Tab | Switch editor/chat focus; when Bot is hidden, switch editor/Files if Files is visible. Hidden panes never receive focus. |
| Toggle file sidebar | Ctrl+\\ | Show/hide the launch-directory file tree. |
| Toggle bot pane | Ctrl+Shift+B or `/bot` | Show and focus Bot, or hide it without cancelling work. `/bot show` and `/bot hide` set visibility explicitly. |
| Mouse sidebar toggles | Files top-right « / Bot top-left » | Collapse to three-column rails with one column of padding on each side; reverse arrows expand. Arrows match the pane background. Rails are clickable along their height. Bot's bottom symbol shows the current tab's agent status above full-width document status/messages; each tab also has its own status symbol. |
| Show and focus file sidebar | Ctrl+Shift+E | Reveal the launch-directory file tree. |
| Show and focus Git sidebar | Ctrl+Shift+G or `/git` | Reveal Git and focus changed files for the launch-root repository. |
| Sidebar focus area | F6 (sidebar focus) | Cycle Files/Git tabs, list, Git commit composer, and bottom controls. Left/Right selects tabs or controls when focused; Enter activates. |
| Collapse / parent in sidebar | Left or Backspace | Collapse the current folder or select its parent within the launch-rooted tree. |
| Cycle agent/mode | Shift+Tab | Visit every loaded agent/mode pair. |
| Cycle current mode | Ctrl+G | Cycle only the current agent's modes. |
| Save | Ctrl+S | Save the active document. |
| Quit | Ctrl+Q | Exit safely. |
| New tab | Ctrl+T | Create an unnamed tab. |
| Next tab | Ctrl+Tab or Ctrl+PageDown | Select the next tab. |
| Previous tab | Ctrl+Shift+Tab or Ctrl+PageUp | Select the previous tab. |
| Previously active tab | Alt+0 | Return to the previously active tab. |
| Select tab | Alt+1–Alt+8 | Select a numbered tab. |
| Select last tab | Alt+9 | Select the last tab. |
| Close tab | Ctrl+W, click ×, or `/tab close [number]` | Close a tab, with confirmation for dirty/pending work. Ctrl+W closes the current tab from any pane. |
| Submit chat | Enter | Submit the composer. |
| Insert chat newline | Ctrl+J or Shift+Enter | Insert a newline. |
| Complete chat command | Tab | Complete a slash command without submitting. |
| Move prompt line boundary | Ctrl+A / Ctrl+E | Move to logical line start/end. |
| Delete prompt to end | Ctrl+K | Delete from cursor to line end. |
| Select prompt text | Shift+Arrows or mouse drag | Extend/create prompt selection. |
| Select all prompt/message | Ctrl+Shift+A | Select all prompt text or clicked message text. |

### File sidebar bindings

These fixed bindings apply in **both VS Code and Emacs profiles**, only while
the file sidebar is focused. They are not YAML editor actions; Ctrl+C/X/V in
the editor and prompt keep their existing text behavior.

| Action | Keybinding | Description |
|---|---|---|
| Navigate | Up / Down / Home / End / PageUp / PageDown | Move between visible entries. |
| Expand | Right | Expand a folder or select its first child. |
| Collapse / parent | Left / Backspace | Collapse a folder or select its parent. |
| Open / toggle | Enter | Open a file or toggle a folder. |
| Range selection | Shift+Up / Shift+Down | Extend selection across visible entries. |
| Toggle selection | Ctrl+Space | Toggle the current entry. |
| Select all | Ctrl+A | Select all visible entries. |
| Copy / cut / paste | Ctrl+C / Ctrl+X / Ctrl+V | Use the separate internal file clipboard. |
| Duplicate | Ctrl+D | Create a uniquely named sibling copy. |
| Rename | F2 | Rename one selected entry. |
| Delete | Delete | Confirm permanent recursive deletion; Cancel is default. |
| New folder | Ctrl+Shift+N | Enter a new folder name. |
| Refresh | F5 | Refresh the tree and Git badges. |
| Context menu | Shift+F10 / right-click | Open actions; arrows/Enter choose and Escape closes. |
| Clear / leave | Escape | Clear multi-selection, otherwise focus the editor. |
| Mouse selection | Click / Ctrl+click / Shift+click | Select one, toggle, or select a range. |
| Mouse open / expand | Double-click / click folder arrow | Open a file or toggle a folder. |
| Mouse scroll | Wheel | Scroll without changing selection. |

The context menu also offers **New file**. Copy, cut, paste, duplicate, rename,
delete, new file/folder, and refresh use the same actions as the keyboard.

### Git sidebar bindings

These fixed bindings apply in **both profiles**, only in the indicated Git context.
Tab still switches main panes, Ctrl+Tab switches document tabs, and Shift+Tab
cycles agent/mode pairs. F6 navigates within the sidebar instead.

| Action | Keybinding | Description |
|---|---|---|
| Show Git | Ctrl+Shift+G | Show the sidebar, select Git and focus changes. |
| Sidebar focus area | F6 | Cycle tabs → list → commit composer → bottom controls. Files skips the composer. |
| Select sidebar tab / bottom control | Left / Right | Select when the tabs or controls have focus; Enter activates a control. |
| Navigate changes | Up / Down / Home / End / PageUp / PageDown | Navigate section headers and changed files. |
| Expand / collapse section | Right / Left | Expand/collapse the current section. |
| Range selection | Shift+Up / Shift+Down | Select files within one section. |
| Toggle selection | Ctrl+Space | Toggle the current file. |
| Stage / unstage | Space | Stage selected Changes or unstage selected Staged Changes. On a section header, toggle expansion only. |
| Inspect diff | Enter | Open/refresh a read-only `filename (diff)` tab for the selected file/version; other diff/editable tabs remain open. A section header toggles expansion. |
| Commit | Ctrl+Enter (commit composer only) | Commit staged changes. With nothing staged, ask to save named open repository buffers, stage all changes and commit; Cancel is selected by default. A message is required; conflicts and save errors block commit. |
| Message newline | Enter (commit composer) | Insert a newline; pasted text never submits. |
| Message editing | Arrows / Home / End / Shift+arrows / Ctrl+A/C/X/V/Z/Y | Edit Unicode text with visual-row navigation, selection, internal clipboard, and undo/redo. Text soft-wraps and the box grows to a bounded height, then scrolls. |
| Refresh local status | F5 | Refresh without network access. |
| Context menu | Shift+F10 / right-click | File, section, or repository actions; includes Stage All/Unstage All, Commit, Fetch, Pull, Push and Sync. |
| Clear / leave | Escape | Close menu/diff, clear multi-selection, or return to editor; retain commit draft. |
| Diff navigation | Up / Down / PageUp / PageDown / Home / End | Scroll the read-only diff tab. Enter opens/activates its editable file without closing the diff; Escape closes the active diff tab and returns to Git. Normal tab navigation retains previews. Ctrl+W/× closes a tab. |
| Diff view | `v` (diff focus) | Cycle Auto → Inline → Side-by-side. Auto selects side-by-side at 120 actual diff-area columns. Explicit Side-by-side temporarily falls back to inline below 60 columns without forgetting the choice. |
| Diff view menu | Click `▤` label / Shift+F10 (diff focus) | Choose Auto, Inline, Side-by-side, or optional Raw; preserve source-line location when changing full-file modes. |
| Next / previous diff change | `n` / `p` (diff focus) | Jump between changes in complete-file views, with change counts and all unchanged context visible. |
| Mouse selection | Click / Ctrl+click / Shift+click | Inspect a file, toggle selection, or select a range. Modified clicks do not open diffs. |
| Mouse actions | Click [+]/[−], branch name, ↓, ↑, or ⟳ | Stage/unstage, open branch actions, pull, push/publish, or sync. Section [+]/[−] acts on the whole section. |

Ctrl+Enter in the editor retains its live-review Keep action; Git composer focus
does not resolve document review. The Commit button and context menu provide a
fallback when a terminal cannot distinguish Ctrl+Enter.
Clicking the commit message places the cursor in its wrapped visual row; wrapped
lines do not insert newlines into the submitted message. The Commit button asks
for save/stage-all confirmation only when no changes are already staged.

### Available YAML editor actions

| Action | Description |
|---|---|
| `left` | Move the cursor left. |
| `right` | Move the cursor right. |
| `up` | Move the cursor up. |
| `down` | Move the cursor down. |
| `home` | Move to the beginning of the logical line. |
| `end` | Move to the end of the logical line. |
| `delete` | Delete the character or selection at the cursor. |
| `backspace` | Delete backward, including the selected text. |
| `kill_line` | Delete from the cursor to line end or remove an empty line. |
| `bold` | Wrap a selected Markdown range in bold markers. |
| `italic` | Wrap a selected Markdown range in italic markers. |
| `bold_or_left` | Wrap a selection in bold markers; otherwise move left. |
| `italic_or_kill_line` | Wrap a selection in italic markers; otherwise delete/kill the line. |
| `mark` | Start sticky selection at the cursor. |
| `select_all` | Select the complete document. |
| `cut` | Cut the current selection to the internal clipboard. |
| `copy` | Copy the current selection to the internal clipboard. |
| `paste` | Paste from the internal clipboard. |
| `undo` | Undo the last ordinary editor edit. |
| `redo` | Redo the last undone editor edit. |
| `none` | Disable this keybinding. |

`bold`/`italic` act only on a selection. The conditional actions format a selection,
otherwise move left or kill the line. `mark` starts selection; arrows extend it and
Escape clears it. Selecting Up/Down uses logical line boundaries. Unknown actions
reject the profile. `/keys` shows resolved bindings.

### Default profile keybindings

#### VS Code profile

| Action | Keybinding |
|---|---|
| Close current tab (global) | Ctrl+W |
| Toggle bot pane (global) | Ctrl+Shift+B |
| Show Files / Git (global) | Ctrl+Shift+E / Ctrl+Shift+G |
| Sidebar focus area (sidebar only) | F6 |
| Diff view / next / previous change (diff only) | `v` / `n` / `p` |
| `home` | Ctrl+A |
| `end` | Ctrl+E |
| `bold` | Ctrl+B |
| `italic_or_kill_line` | Ctrl+K |
| `mark` | Ctrl+Space |
| `copy` | Ctrl+C |
| `cut` | Ctrl+X |
| `paste` | Ctrl+V |
| `undo` | Ctrl+Z |
| `redo` | Ctrl+Y or Ctrl+Shift+Z |

#### Emacs profile

| Action | Keybinding |
|---|---|
| Close current tab (global) | Ctrl+W |
| Toggle bot pane (global) | Ctrl+Shift+B |
| Show Files / Git (global) | Ctrl+Shift+E / Ctrl+Shift+G |
| Sidebar focus area (sidebar only) | F6 |
| Diff view / next / previous change (diff only) | `v` / `n` / `p` |
| `bold_or_left` | Ctrl+B |
| `right` | Ctrl+F |
| `up` | Ctrl+P |
| `down` | Ctrl+N |
| `home` | Ctrl+A |
| `end` | Ctrl+E |
| `italic_or_kill_line` | Ctrl+K |
| `delete` | Ctrl+D |
| `backspace` | Ctrl+H |
| `mark` | Ctrl+Space |
| `cut` | Ctrl+X |
| `copy` | Alt+W |
| `paste` | Ctrl+Y |
| `undo` | Ctrl+Z |

These are familiar editing subsets, not complete emulator/key-chord compatibility.
Escape clears the mark. Shift+Arrow, mouse selection, and the built-in movement keys
are also available from either profile.

## Custom agents

Built-in agents live in the repository's `assets/agents/`, one Markdown file per
agent: `01-planner.md`, `02-blogger.md`, and any additional definitions. YAML frontmatter holds `name` and an
optional `description`; the Markdown body is the prompt, using the same format as
custom agents below. Names must be nonempty and unique (case-insensitive), and
built-in prompts must be nonempty.

The build automatically embeds all `.md` files in filename order, which is also
picker/rotation order. Numbered filenames keep the order explicit. Edit a file or
add another (for example, `03-reviewer.md`) and rebuild Qued—no Rust registry
changes are needed. Installed binaries need no external copy of the files. This
does not modify your home-directory configuration.

### Built-in writing guidance

- **Blogger** focuses on audience, voice, factual accuracy, search intent, natural
  keywords, descriptive headings, and accessibility—not keyword stuffing or promises
  of rankings. For a new complete blog post it is instructed to include valid YAML
  frontmatter, following your publishing schema when supplied. Without a schema it
  uses conservative draft fields: `title`, `description`, `slug`, `tags`, `draft: true`.
  It preserves existing/unknown metadata and publication state, does not invent
  authors, dates, or URLs, and does not add frontmatter to excerpts or unrelated text
  unless requested. Supply a site-specific example when field names matter.
- **Planner** separates requirements from assumptions and recommendations, and
  produces scoped, actionable plans with dependencies, risks, and testable acceptance
  criteria. It avoids invented approvals, deadlines, and unnecessary complexity.
- **Reviewer** prioritizes accuracy, clarity, structure, consistency, and accessibility.
  Essential corrections are distinguished from optional polish. Blog reviews may
  include SEO/frontmatter checks; unrelated documents are not forced into a blog template.

All three are mode-aware: Chat provides discussion or suggestions; Agent may make
requested revisions through the structured edit tool. Asking only for review should
not trigger speculative edits. Research requires local permission, and unsupported
claims should be flagged. These are model instructions, not guaranteed output checks:
inspect generated text, facts, and frontmatter before publishing. Mock mode does not
run these prompts through a model.

### Runtime custom agents

For runtime custom agents, create `agents/copyeditor.md` beneath the configuration directory:

```markdown
---
name: Copyeditor
description: Reviews clarity and consistency
---

Preserve the writer's meaning and voice. Flag claims needing verification.
In Chat mode, suggest corrections. In Agent mode, make requested revisions
through the structured edit tool; do not edit when asked only for feedback.
```

Names must be nonempty and unique, including against all built-in definitions. Files with
invalid frontmatter produce a warning while valid files continue loading.
`/agents` opens the picker; `/agents Copyeditor` selects one. Shift+Tab cycles all
agent/mode pairs: Chat then Agent for each loaded agent before moving to the next.
Custom agents join automatically after the built-ins in filename order. Ctrl+G
cycles modes for the current agent only. Selection and per-agent modes are saved.

In live mode, the selected agent's instructions become the system prompt. Agent
instructions never override local permissions or edit-review validation.
API keys come from provider environment variables, never this YAML.
See [live AI](live-ai.md) for provider setup, privacy, and permissions.
