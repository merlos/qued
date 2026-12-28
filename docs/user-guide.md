# User guide

## Editor and focus

Start with `qued [file]`. Type in the editor. Tab key switches editor/chat focus.

## Document tabs

Open another file with `/open "a file.md"` or the file explorer to open it in a new tab. Clicking an existing open file activates its tab instead of opening a duplicate. The tab strip shows the filename, an unsaved `●` marker, and a review `◇` marker. Click a title to activate it, `×` to close it, or `+` to create an unnamed document. **Ctrl+W** closes the current tab from any pane in both profiles. Closing dirty or pending work uses the existing Save/Discard/Cancel confirmation; closing the last tab leaves a fresh unnamed document rather than exiting. Emacs Cut uses **Ctrl+X** instead of Ctrl+W.

Use **Ctrl+Tab** for the next tab and **Ctrl+Shift+Tab** for the previous tab. **Ctrl+PageDown / Ctrl+PageUp** are portable fallbacks for terminals that do not report modified Tab keys. **Alt+1–Alt+8** select tabs 1–8, **Alt+9** selects the last tab, and **Alt+0** returns to the previously active tab.

`/tab next`, `/tab prev`, `/tab last`, `/tab back`, `/tab new`, `/tab close [number]`, and `/tab <number>` provide command fallbacks. `/tabs` is an alias for tab navigation help.
Arrows move; Shift+arrows select. Ctrl+Left/Right moves by word. Home/End moves to
line boundaries, Ctrl+Home/End to document boundaries, and PageUp/Down by ten lines.
Ctrl+Space starts a selection at the cursor; arrows then extend it until Escape
clears it or an edit replaces it. While selecting (including Shift+arrow or mouse
selections), Up/Down first extends to the current logical line's start/end, then
to successive line boundaries, not soft-wrapped display rows.
Ctrl+B wraps selected text in `**bold**`; Ctrl+K wraps it in `*italic*`.
These source edits are undoable and are not automatically saved.
Ctrl+A/E moves to the beginning/end of the current line. Without selected text,
Ctrl+K deletes from the cursor to line end, preserving the newline. If the line
is already empty, Ctrl+K removes it, including its newline (or the preceding
newline for an empty final line). At the end of a nonempty line it does nothing.
In the Emacs profile, Ctrl+B still moves left when no text is selected.
Click to position the cursor, drag to select, and use the wheel to scroll.
Long lines soft-wrap at word boundaries without changing the document. Words
that fit stay together on the current or next visual line; only words wider than
the available space split at grapheme boundaries. The same rule applies to the
prompt, chat messages (including Markdown replies), and wrapping interface text
such as statistics, activity, model footers, errors, and wizard instructions.
Cursor movement and mouse positioning continue to use the underlying logical
line. Original spaces, tabs, and newlines remain intact when editing or copying;
trailing whitespace beyond a visual row's width is not drawn.

Copy/cut/paste editing shortcuts use a local internal clipboard. Terminal paste
is also supported through bracketed paste. Pasted newlines never submit chat.
The clipboard is shared by the editor and agent prompt. In the prompt, select with
Shift+arrows or mouse dragging; typing or pasting replaces selected text.
With the default profile, Ctrl+C copies, Ctrl+X cuts, and Ctrl+V pastes.
The Emacs profile uses Alt+W, Ctrl+W, and Ctrl+Y respectively.
Drag text within a chat message (including agent replies) to select it, then copy
with your profile's shortcut or Ctrl+Shift+C. Messages are read-only; cut never
deletes a reply, and paste always inserts into the prompt. Copied replies retain
Markdown source, tabs, and original line breaks, not display wrapping; unsafe
terminal controls are replaced with visible replacement characters.
Ctrl+Shift+A selects the whole prompt, or the whole message after clicking its text.
Ctrl+A still moves to the prompt line start. These shortcuts use the internal
clipboard, not the system clipboard.
Undo/redo follows the selected editing profile; `/keys` shows the actual bindings.
Terminal paste also works in `/connect` text and API-key fields. API keys remain
masked; surrounding whitespace and pasted line breaks are discarded.
On the `/connect` provider and credential-source lists, use Up/Down and Enter or
click a row. Editable wizard fields display the terminal cursor, including the
masked API-key field.

At widths >=124 columns, panels have at least 80 and 40 usable columns. Below
that, the editor sits above chat. Terminals smaller than 30×10 show a resize message.
The editor and prompt use lighter, borderless background panels. Submitted messages
use the same lighter background; agent replies stay on the standard background.
The filename and unsaved-change marker appear in the bottom status line before
the line/column numbers; the editor and assistant headers are empty. Messages are labeled `You:` or with the
responding agent's name (for example, `Planner:`); changing agents does not rename
earlier responses. `You:` uses the theme's green color, while agent names use the
accent color. The agent name below the prompt matches its chat heading; the model
label and Chat/Agent mode stay muted. Running activity and a full-cycle spinner appear directly below
the responding agent's name, together with the Escape cancellation hint. The prompt
panel includes the selected agent, mode, and model, for example `Planner Chat · provider:model:25b`.
The spinner smoothly cycles through rainbow colors; activity text stays muted.
A blank row separates the prompt text from this label when space permits. In the
side-by-side layout, the prompt panel's bottom edge aligns with the editor panel.
Completed replies end with the model used for that response; changing models does
not relabel earlier replies. Older saved replies without model metadata remain
unattributed. Mock responses and the mock prompt label explicitly say `mock (offline)`.
The bottom bar shows the filename, unsaved-change marker, and cursor position,
without focus, agent, model, or theme names.
It also shows Unicode word and character counts (characters are grapheme clusters),
the live document's UTF-8 size, and total input/output tokens observed during this
application run. Size uses decimal units: b below 1,000 bytes, then KB, MB, and GB.
Counts include unsaved text, not mock previews or deleted diff rows; the bar wraps
on narrow screens so these statistics remain visible.

Completed live replies show `in <tokens> out <tokens> · <rate> tk/s` beside their
original model. Counts come from the provider and include all tool-generation rounds;
speed is output tokens divided by combined provider request time, including network
latency and reasoning but excluding local tools and permission waits. `?` means
unreported usage or unavailable speed; `123+?` means at least 123 known tokens with
additional usage unknown. Cancelled/failed requests retain reported rounds but may
have unreported consumption. Mock replies stay explicitly offline without invented
usage. `/new` does not reset run totals; resuming history does not count old usage
again. Per-response metrics are saved only when session persistence is enabled.

Bot replies use Markdown colors for headings, bold/italic emphasis, inline and
fenced code, links/images, block quotes, and strikethrough, including while streaming.
Markdown markers remain visible, and long lines wrap without losing their colors.
Submitted messages and system output stay plain. Links and images are only colored
text: the renderer does not open URLs or fetch content. Code blocks use a code color,
not language-specific syntax highlighting.

## Programming-language highlighting

Open a UTF-8 code file normally (`qued main.rs` or `/open main.rs`). Qued bundles
Tree-sitter grammars and highlighting queries for these languages:

| Category | Languages |
|---|---|
| Systems | Rust, C, C++, Go |
| Application | Python, Java, C#, Ruby, PHP, Swift, Kotlin |
| Web | JavaScript, JSX, TypeScript, TSX, HTML, CSS |
| Scripting | Bash, Lua |
| Queries | SQL |
| Data/configuration | JSON, YAML, TOML, XML |
| Documentation | Markdown, with labeled fenced code blocks for the languages above |

Language detection uses the filename extension (case-insensitive), plus `Gemfile`,
`Rakefile`, `.bashrc`, `.bash_profile`, and `.zshrc`. `.h` defaults to C; use
`/language cpp` for C++ headers. Unknown extensions remain plain text. Unnamed
documents retain Markdown-source colors by default.

- `/language` reports the current tab's language.
- `/language list` lists accepted language names.
- `/language python` (or another listed name) overrides detection for this tab.
- `/language plain` disables all syntax/Markdown colors.
- `/language auto` restores filename detection.

Overrides last only for the current tab and application run; saving an automatically
detected document under a new extension changes its language. The commands never
change the source text or save it.

Colors update after typing, paste, undo/redo, and successful agent edits. Incomplete
code is allowed. Parsing runs in the background and caches the exact source snapshot;
while new colors are being prepared, the editor may briefly show unhighlighted code.
Selection backgrounds remain visible. During review, red/green diff foregrounds
take precedence on deleted/added rows; unchanged rows retain syntax colors.
JSON property names use the theme's accent color, while string values (including
strings inside arrays) use green; nested objects follow the same distinction.

Markdown keeps its existing visible-source heading/emphasis/frontmatter styling.
Fences such as `` ```rust `` or `` ~~~python `` receive language-specific colors
in the editor; unknown/unlabeled fences keep the basic code color. Bot reply fences
still use the basic code color. Embedded languages inside HTML/XML and custom
grammar loading are not currently supported.

Highlighting is optional: buffers larger than **1 MiB**, unsupported languages, and
parser failures fall back to basic Markdown/plain text without blocking editing or
saving. Changed snapshots are currently re-highlighted as a whole, not incrementally;
large-file parsing optimizations remain future work.

## Pane visibility

Files and Bot are visible by default. Later launches restore your saved hide/show
choices. The launch-directory tree and chat draft/history remain intact when hidden.

- Files spans the full terminal height, beside tabs, editor, status, and messages.
  Its header simply says **Files**. Click **`«`** at its top-right to collapse it,
  or **`»`** atop its padded rail to expand it.
  **Ctrl+\\** toggles it; **Ctrl+Shift+E** shows and focuses it.
- Click **`»`** at Bot's top-left to collapse it, or **`«`** atop its padded right rail to expand it.
  **Ctrl+Shift+B** toggles it in both profiles without conflicting with Ctrl+B
  formatting. `/bot` is the portable fallback; `/bot show` and `/bot hide` are explicit.
- Opening Bot focuses its preserved prompt. Hiding Bot moves focus to the editor
  only if Bot was focused; otherwise focus stays where it was. Tab skips hidden
  panes, switching editor/Files when Bot is hidden and Files is visible.
- Each document tab shows its own agent-status symbol, separate from its unsaved
  marker: **○** idle, an animated spinner working, **✓** done (including offline
  mock replies), **!** error, or **–** cancelled. Permission/question waits use
  a yellow spinner. Mock responses remain explicitly labeled offline in chat.
- Collapsed Bot shows the **current tab's** status at the bottom of its rail.
  The rail ends above document status and messages, which continue across the
  full width below Bot whether it is expanded or collapsed.
  Switching tabs never transfers another tab's activity or completion status.
  A Done badge (including mock completion) resets to Idle when you leave that tab
  after visiting it. A response completed on an inactive tab keeps its Done badge
  until you visit and leave it; running, error, and cancelled states are unchanged.
  This acknowledges the indicator only—it does not clear chat or pending edits.
  Status remains in memory for this run; new/resumed conversations reset the
  current tab to Idle. Unrelated file errors do not change agent outcomes.
- Collapsed rails are three columns wide: one symbol column with a blank column
  on each side. Their arrows use the same background as the original pane.
  Rails remain clickable along their height; the rest of their pane's
  space returns to the editor. The bottom rows contain document status and messages,
  not toggle buttons. At very small terminal heights, statistics may be clipped
  to preserve a usable editor and prompt. Narrow terminals keep Bot stacked below
  the editor when expanded.
- There is still only one live request and a shared conversation/prompt. An edit
  finishing while another tab is active is rejected as stale rather than applied
  to that other document; return to the originating tab before completion.
- Hiding Bot does **not** cancel a response or approve any tool. Permission and
  question popups remain visible and require the usual explicit decisions.

## Git source control

The left sidebar has **Files** and **Git** tabs. **Ctrl+Shift+G** or `/git`
opens Git; **Ctrl+Shift+E** selects Files. Views preserve their in-run selection,
tree expansion, and commit draft.

Git uses the repository containing the **launch directory**, not the active
document or `/cd` workspace. Launching from a subfolder still shows the full
repository's status. Git must be installed; outside a repository the sidebar
displays an explanation. Nested repositories, submodule management, and
multiple-repository selection are not implemented.

Repository roots are resolved to the same canonical paths as open documents.
On Windows, alternate separators and short-name aliases therefore do not bypass
unsaved-buffer staging checks or prevent clean tabs from reloading after a
branch switch.

### Review, stage, and commit

- **Staged Changes** and **Changes** distinguish the index from saved working files.
  Partially staged files appear in both; the tab count includes each file once.
  Conflicts are marked `U`.
- Arrows, Home/End, and PageUp/Down navigate; Left/Right collapses/expands sections.
  Shift+arrows/Shift+click selects a range within one section; Ctrl+Space/Ctrl+click
  toggles files.
- Enter or an ordinary click opens a **read-only `filename (diff)` tab**.
  Different files have independent tabs and scroll positions; staged and unstaged
  versions of the same file have separate tabs. Reopening the same file/version
  refreshes its existing diff tab. Editable tabs and unsaved buffers stay separate.
  It shows the **complete file**, including all unchanged lines, with old/new
  line numbers, red removals, green additions, and stronger changed-word highlights.
  Long lines soft-wrap without changing source text. No context is collapsed.
  **Unchanged lines retain syntax highlighting** in inline and Before/After views,
  using the same filename-detected languages and theme as the editor, including
  Markdown headings/emphasis/frontmatter and labeled code fences. Each complete
  version is parsed independently in the Git worker so multiline comments, strings,
  and fences remain correct even when their opening lines changed. Added/deleted
  lines keep their diff colors and word highlights; Raw and fallback summaries
  are unchanged. Unsupported files remain plain. No new setting or shortcut is needed.
  Staged views compare **HEAD → index**; unstaged views compare **index → saved disk**.
  The title makes clear which changes will be committed. Untracked/new files show
  all additions; deleted files show all removals. Conflicts use HEAD as Before.
  These are immutable versions: later saves do not change an already-open diff.
- **Auto** uses inline below **120 columns in the actual diff area**, and aligned,
  synchronously scrolling **Before | After** panes at 120 columns or more.
  Press **`v`** to cycle Auto → Inline → Side-by-side, or click the **`▤` view label**
  to choose a mode. **Shift+F10** also opens this menu, which includes optional Raw.
  Explicit modes are remembered for the application run. Side-by-side temporarily
  falls back to inline below 60 diff columns and returns when space permits.
  Switching modes/resizing retains the current source-line location.
- The diff opens at the first change, with change and added/removed line counts.
  **`n` / `p`** jumps to next/previous change in full-file views. Arrows,
  PageUp/PageDown, Home/End, or the wheel scroll through all contents.
  Escape closes the diff; Enter opens the editable file when it still exists.
  Tab navigation retains each preview; **Ctrl+W** or its **×** closes it.
  Enter activates an existing editable tab or opens a new one, retaining the diff.
  Missing final newlines are indicated.
  Binary/non-UTF-8 files, symlinks/submodules, and files exceeding the detailed
  preview limit (1 MiB combined text / 20,000 combined lines) show an explicit
  fallback summary rather than a truncated file.
- Space stages selected Changes or unstages selected Staged Changes; row
  `[+]`/`[−]` buttons do the same. On a section header, Space/Enter only toggles
  expansion. Section buttons and the context menu offer Stage All/Unstage All.
- Git stages **saved disk content**, never unsaved editor text. Save selected
  unsaved files separately first; Qued warns rather than saving silently.
  Unstaging changes only the index, never your working files.
- **F6** moves from the list to the multiline commit composer. Text **soft-wraps**
  without inserting newlines; the box grows with visual lines up to a bounded
  height that leaves the file list visible, then scrolls to keep the cursor visible.
  Arrows and Home/End navigate visual rows; mouse clicks place the cursor.
  Enter inserts an actual newline; pasted text never submits.
- **Ctrl+Enter**, the **Commit** button, or Shift+F10 commits existing staged
  changes only. If **nothing is staged**, Qued asks **Save & stage all?** with
  **Cancel selected by default**. Confirming saves dirty named open repository
  buffers, stages all current repository changes (including unopened/untracked
  files and deletions), then commits the submitted message. This is explicit
  consent, not automatic saving/staging. Save errors or external-change guards
  stop staging/commit; unnamed or outside-repository dirty buffers must be saved
  separately first. Finish agent/edit review before confirming.
  Empty messages and unresolved conflicts prevent commit. Failed commits retain
  the draft and already saved/staged changes; success clears the submitted draft.
  Nothing is automatically pushed.
- Right-click or **Shift+F10** opens file/section/repository actions.
  Escape closes menus, clears selection, or leaves the sidebar; commit drafts
  remain in memory for this run and are not persisted.

### Branches and remote operations

A compact strip stays beneath **both sidebar tabs**:

```text
main ▾       ↓2  ↑1       ⟳
```

- The **branch name** opens a searchable local-branch menu with Switch,
  Create-and-switch, and Publish. Detached HEAD and ongoing Git operations
  are indicated.
- **↓** pulls **fast-forward only**, without automatic stashing.
- **↑** pushes; without an upstream it opens a remote picker to publish the branch.
  Configure remotes outside Qued first.
- **⟳ means Sync**, not refresh: **fetch → fast-forward-only pull → push**.
  Errors/divergence stop the sequence. Earlier successful steps remain completed.
  Qued never automatically merges, rebases, stashes, or force-pushes.
- **Fetch** is a separate menu action: update remote information without changing
  working files. Counts reflect locally known remote refs, normally the last fetch.
  There is **no automatic background fetch**.
- **F5** refreshes local status without networking. Visible-sidebar local status
  also refreshes roughly every three seconds and after Git actions.
- **F6** cycles tabs → list → Git composer → bottom controls; Files skips the
  composer. Left/Right selects a bottom control; Enter activates it.
  A contextual hint explains the focused control. Tab still switches main panes,
  Ctrl+Tab switches document tabs, and Shift+Tab cycles agents.

Git runs in the background with bounded output and two-minute per-command
timeouts. Progress appears in the strip. Git uses existing Git/SSH credentials,
hooks, and signing configuration; Qued stores no Git credentials and disables
interactive credential prompts. Authentication/signing/hook problems may need
resolution outside Qued. Mutating Git work must finish before normal quit.

Save unsaved buffers and finish agent/review work before commit, branch switching,
pull, or sync. Editing waits during operations that can change the working tree.
Afterward, unchanged saved open buffers reload from disk **without writing files**,
retaining old text in ordinary undo. Deleted/unreadable files keep their buffers
with a warning; external-change save guards remain in effect.

Command fallbacks: `/git refresh`, `/git fetch`, `/git pull`, `/git push`,
`/git sync`, `/git branches`, and `/git commit` (uses the local commit draft).
Hunk staging, stash/history/amend, discard/reset, remote configuration, and a
conflict-resolution UI remain future work.

## Files

- Ctrl+S or `/save` saves the current document.
- For an unnamed document, Ctrl+S, `/save`, or `/sa` then Enter opens a filename
  popup. Type or paste a path (spaces need no quotes here); Enter saves and Escape
  cancels. Relative paths use the chat workspace. Save errors stay in the popup
  so you can correct the filename.
- `/save "new name.md"` saves to an unused path; existing unrelated files are not overwritten.
- `/open "file.md"` opens text, or creates an empty document at a missing filename.
- `/files [directory]` opens the file sidebar; its starting folder is the launch directory. Opening a file keeps the sidebar visible.
- The sidebar is an expandable tree rooted at the directory where Qued launched.
  Right expands a folder (or selects its first child); Left/Backspace collapses
  it or selects its parent. Enter opens a file or toggles a folder. Expansion
  survives opening files and refreshes during the current run. There is no `../`.
- Click selects; double-click opens/toggles; click the folder arrow to expand.
  Shift+Up/Down or Shift+click selects a range, Ctrl+Space or Ctrl+click toggles
  individual entries, and Ctrl+A selects all visible entries. Collapsing a folder
  clears hidden selection targets. Escape clears multi-selection, then leaves.
- With sidebar focus, Ctrl+C/X/V copies/cuts/pastes **files**, using a separate
  internal clipboard. Paste targets the current folder, or the current file's
  parent; a blank-space right-click targets the launch root. Copy/duplicate use
  saved disk contents, not unsaved buffers.
- Ctrl+D duplicates to `name copy.ext` (then `name copy 2.ext`, etc.). F2 renames
  one item. Ctrl+Shift+N creates a folder. F5 or `/files refresh` refreshes the tree.
- Right-click or Shift+F10 opens a keyboard/mouse menu with Open, Expand/Collapse,
  Copy, Cut, Paste, Duplicate, Rename, Delete, New File, New Folder, and Refresh.
  Right-clicking inside a multi-selection preserves it; other entries become the
  target. Disabled actions are muted. Arrows/Enter choose; Escape closes.
- Delete opens a **permanent deletion** confirmation, including recursive folder
  contents. Cancel is default; choose Delete or press `y` to confirm. There is no
  trash or filesystem undo. Selected parents cover selected descendants once.
- Existing destinations are never silently overwritten. Renames/moves update open
  tab paths; save dirty affected tabs and resolve reviews first. Close affected
  tabs before deleting. File operations cannot start while an agent is active.
  Recursive operations run off the terminal loop; input waits until completion.
  A batch error reports earlier completed items rather than pretending rollback.
- Copy/move currently refuse symbolic links and special files rather than following
  them. Symlink directories cannot expand, and operations cannot traverse symlink
  parents or leave the launch root. Moves are copy-then-delete (sources are kept
  until copying succeeds); filesystem metadata preservation is limited to permissions.
- `/cd <directory>` changes the chat workspace, not the open document's path.
- `/ls [directory]` prints a user-requested listing in chat.

Paths containing spaces need quotes. Relative command paths use the chat workspace.
`~/` expands to your home directory. Missing parent directories are not created.
Commands use shell-style quoting, including on Windows: use forward slashes
(`/open 'C:/Users/My Name/main.py'`) or single-quote backslash paths
(`/open 'C:\Users\My Name\main.py'`) so backslashes are preserved.
The filename popup accepts literal paths without shell quoting.

Opening another file or exiting with dirty content displays a save/discard/cancel
confirmation. For an unnamed file, choosing save opens the filename popup; saving
successfully continues the original operation. Escape returns to the confirmation.
Popup questions and answers use distinct colors, with one answer per line. Use
Up/Down and Enter, click an answer, or press its displayed shortcut. Escape cancels
where shown. This interaction is consistent across confirmations, permissions,
provider setup, credential warnings, model selection, and command suggestions.
If a saved file changes on disk, Ctrl+S and explicit saves show **File changed on disk. Do you want to overwrite it?** Yes is selected by default. Press Enter or `y` to overwrite, `n` or Escape to cancel, or `s` to open Save As and choose another filename. No and Escape leave the document and disk unchanged.

Existing symlinks resolve to their targets. NUL-containing or non-UTF-8 files are
rejected, as are files larger than 8 MiB.

External changes are checked when saving. If a file changed or disappeared, save
to a new filename or cancel/reopen. Private recovery checkpoints are enabled by
default; `/recover` opens a newest-first snapshot picker showing a short identifier,
age, and document path (or `[Untitled]`). Use Up/Down and Enter or click a snapshot;
Escape closes the picker. Selecting a snapshot or using `/recover <id>` restores
into the editor without writing the document, after any unsaved-change confirmation.
`/recover delete <id>` deletes a snapshot. Checkpoints are not a substitute for explicit saves.

## Search

In chat, `/find "text to find"` selects the next match, wrapping to the start.
`/replace "old text" "new text"` replaces all occurrences in one undoable edit.
Use `""` as the replacement to delete occurrences.

## Chat and context

Enter submits. Ctrl+J inserts a newline; Shift+Enter works in terminals that
distinguish it. Typing `/` shows suggestions: arrows select, Enter completes and
runs the highlighted command, and Tab completes without submitting so you can add
arguments. For example, `/co` then Enter opens `/connect` immediately.
Typing `/` as the first character also opens the full command list when the prompt
already contains text. Suggestions match only the prefix before the cursor;
completion preserves the text after the cursor as command arguments.
Slash commands are not echoed as `You:` messages in either mode; command output
and errors remain visible, and successful commands can still be recalled with Up.
`/help` lists commands; `/version` displays the running Qued version (for example,
`qued 0.5.0`), the same package version reported by `qued --version`.
Command errors appear in red directly above the prompt hints; failed input stays
in the prompt for correction. Long errors wrap across up to three lines.
Long prompt lines wrap within the composer. Up on the prompt's first visual line
recalls older submitted prompts; Down on its last visual line moves toward newer
prompts and eventually restores the unsent draft. Within a multiline or wrapped
prompt, Up and Down move between visual lines instead.
Ctrl+A and Ctrl+E move to the start and end of the current logical prompt line.
Ctrl+K deletes from the cursor to that line's end, preserving its newline and the
following lines. These shortcuts work in both editing profiles and in the editor;
soft wrapping does not change which logical line they operate on.
Escape clears a prompt/message selection first, otherwise clears unsent input
(while an agent is running, Escape always cancels it). Ctrl+C copies selected text
while running; without a selection it cancels. Shift+Up/Down selects prompt text
without recalling history. PageUp/PageDown or the wheel scroll chat. Scrolling
away from the bottom stops auto-follow until you return to the bottom.
Shift+Tab cycles agent/mode pairs from either pane without changing focus. With
only Planner and Blogger, the cycle is Blogger Chat → Blogger Agent → Planner
Chat → Planner Agent → Blogger Chat. Additional built-in and custom agents join
in agent-list order. Each agent's
modes are visited in order (currently Chat, then Agent), starting at Chat when
moving to another agent even if that agent previously remembered Agent mode.
Ctrl+G cycles only the selected agent's mode; `/mode chat` and `/mode agent`
select explicitly. Rotation saves the agent and mode together; if saving fails,
neither changes. Each agent's mode, the selected agent, and the model are saved
to `config.yaml` and restored on the next launch.
On the first launch in a pristine environment, Planner starts in Agent mode and
the agent panel has keyboard focus. Later launches restore the user's saved agent
and mode selections.
`/agents` then Enter opens an agent picker with names and descriptions. Use Up/Down
and Enter, or click a row, to select and remember an agent. Escape closes without
changing the agent. `/agents <name>` selects directly without opening the popup.

Live agents can open a question popup with up to three suggested answers plus Other
for custom text. Use Alt+Left/Right or Previous/Next to revisit answers. Batches end
with an editable summary and explicit Confirm answers; single answers submit directly.
Escape cancels the agent turn. While answering, Tab/Shift+Tab navigate the popup,
not panes or agents. See [agent questions](live-ai.md#agent-questions) for controls
and what is sent to the provider.

Select editor text and switch to chat. `Selected line X` or `Selected lines X:Y`
appears above the prompt, and the current selection is automatically snapshotted and sent as important
context with the next live prompt—no additional command is required. The snapshot
can also be the target of a proposed edit. If there is no current selection,
`/attach` pins the selection for later prompts, `/attach document` explicitly pins
all text, and `/attach clear` removes that pinned context. Later edits can make a
pinned snapshot stale. Mock mode sends nothing to a provider. Live mode sends the
selection or pinned attachment and committed history to the selected provider.

`/new` clears active chat/context/temporary grants but keeps the open document.
`/models` immediately lists configured and cached models while refreshing provider lists
in the background; the open picker updates when results arrive. Type in the picker to
filter model identifiers by a case-insensitive match anywhere in the string; Backspace
removes search characters. `/models <provider::model>` selects and remembers one.
`/models mock` returns to offline mode. `/compact` summarizes committed live
history while retaining the visible transcript. `/cancel` stops an active request.
Optional persistence and recovery are described in [live AI](live-ai.md).

## Offline review demonstration

`/demo` proposes uppercase text for attached context, current selection, or the
whole document, in that priority order. `/rewrite "replacement"` proposes the
supplied text. These are deterministic local demonstrations, not model output.

The editor remains usable while mock changes are pending. It previews the proposed
document directly in the editor, with proposed replacement text highlighted. The
bottom review line keeps the acceptance controls visible. Alt+] and Alt+[ move
between changes, Ctrl+Enter keeps the active change, and Ctrl+Backspace rejects it.
These modified keys require terminal enhanced-keyboard support; `/changes keep` and
`/changes reject` are portable alternatives. `/changes keep-all` and `/changes
reject-all` resolve the complete proposal. Ordinary typing, Enter, and Escape never
accept changes. Acceptance is not a save and can be undone.

If you edit the document while changes are pending, Qued preserves your edit and
closes the now-stale review layer rather than overwriting your work. Saving while a
proposal exists saves only the unchanged accepted document.

On quitting/opening during review, saving-and-continuing saves accepted text and
discards the proposal. Cancel the confirmation to return to review.

## Live edits and file permissions

When you answer an agent's question, the confirmed question/answer summary appears
before its continuing response. The thinking spinner and the agent's comments
appear below that summary, so follow-up text never jumps above your answers.

Chat mode has no edit tool and never changes files. Agent mode sends a snapshot of
the complete open document; selections are important context, not edit boundaries.
The agent can stage exact targeted changes in multiple non-overlapping batches,
or send a complete new draft/rewrite in ordered document chunks. All changes stay
staged until explicit finalization and successful request completion. Truncation,
invalid batches, or missing finalization discard the whole set, not just its last
piece. Configure per-generation output budgets in [configuration](configuration.md#output-budgets).
**Live Agent edits apply and save automatically before review**, after successful
completion and revision/original-content validation. Unnamed documents automatically
use a private temporary backing file while staying “[Untitled]”. Ctrl+S still asks
for a real filename; after Save As, Agent edits and review Undo continue on that file.
Temporary backing is cleaned up on close; enabled recovery retains pre-edit snapshots
and unsaved untitled text checkpoints for explicit restoration after interruptions.
The automatic save includes the whole file, including existing unsaved text. Editing
during generation is allowed, but makes an older generated result stale and unapplied.
External disk changes and failed saves leave the editor unchanged.

The editable unified diff shows old/new line numbers, red `−` removals, green `+`
additions, and stronger word-level highlights. Deleted lines and diff headers are
review-only; clicking live added/context lines positions the normal editing cursor.
Moving the cursor into a pending change selects and highlights that block. Clicking
a removed line or a block's change header also selects it without moving the text
cursor. Click its `Ctrl+Enter Keep` or `Ctrl+Backspace Undo` label to act directly
on that block; no modifier key is needed. Moving into unchanged context retains
the last selected block, and the keyboard shortcuts act on the highlighted block.
Long lines wrap with aligned continuation rows. Full context is shown by default;
`/changes collapse` shows three context lines per diff group, and `/changes expand`
restores the full document. Keyboard navigation into hidden context expands it.

- Alt+[ / Alt+] selects a change.
- Ctrl+Enter or `/changes keep` saves your current text and confirms the change.
- Ctrl+Backspace or `/changes undo` reverts it and saves the reversal immediately.
- `/changes keep-all` and `/changes undo-all` resolve all remaining changes.
- `reject` and `reject-all` remain aliases for Undo, for compatibility.

The next pending change is selected after a decision. Kept/undone changes lose
their diff highlights. Typing edits the current live document but is not auto-saved;
Ctrl+S saves it normally. You can add a sentence or delete a word from the agent's
text, then Keep to save and approve your adjusted version. `/changes keep-all`
also saves adjustments to manually protected changes before closing review.
When all changes have been manually protected, the editor shows a clickable
**Ctrl+Enter Keep and save** action for approving your adjusted text.
Keep never restores the agent's original wording. Failed saves/external file
changes preserve your text and review state so you can retry or Save As.
Review Undo also
saves any remaining manual text as part of saving the whole file. Edits outside an
agent change shift its review positions; edits that touch it protect that change
from review Undo, so your work is never blindly replaced. Ordinary Ctrl+Z undo/redo
remains an unsaved editor operation, separate from review Undo.

With recovery enabled, a private pre-edit checkpoint is written before automatic
saving and survives Keep and normal exit. `/recover` can restore it into the editor
for inspection; saving remains explicit. Recovery storage failure prevents auto-apply
unless you explicitly disable recovery. No review state is restored across restarts.

Pending live edits are already on disk: previewers and synchronization tools can see
them before Keep. Review before publishing; Undo cannot reverse external effects.
Quitting/opening during review does not revert saved edits. “Discard” discards only
unsaved text; use review Undo first if you want to reverse saved agent edits.

Escape cancels active agent work from either pane, including thinking, streaming,
tool work, provider waits, and permission waits. Activity and a spinner appear below
the responding agent's name. Escape does not revert edits already applied and saved.

`read_file` and `list_directory` show a permission dialog with the canonical path
and operation. O allows once, S for the session, A persistently for that exact
path/operation/workspace, and N/Escape denies. Approval sends the result to the
provider. Sensitive paths remain excluded. `/permissions` inspects grants;
`/permissions clear` revokes all. `/new`, `/cd`, and `/resume` clear temporary grants.
No agent shell execution, writes, or deletion are available.

## Troubleshooting

- Use `qued --check` to see startup settings and configuration warnings.
- If Shift+Enter submits instead of inserting a newline, use Ctrl+J.
- If a terminal reserves a shortcut, use commands or an alternate profile binding.
- Terminal raw mode, mouse capture, and alternate-screen state are restored on
  normal exit, ordinary errors, unwinding panics, and handled Unix shutdown signals.
  SIGKILL cannot guarantee cleanup; recovery only includes the latest checkpoint.
