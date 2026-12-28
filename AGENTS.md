# Contributor and agent instructions

## Product and current scope

Qued is a Rust terminal Markdown/text editor. Read `MASTER.md` for actual
feature status, `Masterplan.md` for the delivery roadmap, and `README.md` for
usage. The default assistant is mock; live mode uses the `genai` multi-provider
library. Never imply mock responses are live AI or every provider is account-tested.

## Architecture

- `src/main.rs`: CLI, terminal lifecycle, event loop; restore terminal state on errors.
- `src/app.rs`: application state, actions, commands, context, embedded/default and custom agents, mock proposals.
- `assets/agents/*.md`: built-in YAML-frontmatter Markdown agent definitions; `build.rs` embeds all files in filename/picker/rotation order. Numbered filenames preserve the built-in order.
- `src/document.rs`: Unicode-aware document operations, history, safe file handling.
- `src/explorer.rs`: lazy launch-rooted file tree, multi-selection, separate file clipboard,
  keyboard/mouse actions and prompts, anchored background file management and tab-path updates.
- `src/git.rs`: user-driven launch-repository source control, exact status paths,
  serialized bounded noninteractive background commands, diffs, commit drafts,
  branch/remote menus, and sidebar focus/selection. Git is not an agent tool.
  Never silently save/stage, autostash, force-push, or discard buffers;
  worktree-changing commands require saved/review-free tabs and capture UUID/revision
  for clean-buffer reload with retained undo. Render Git only in `src/ui.rs`.
- `src/git_diff.rs`: immutable complete Git versions, bounded line/word comparisons,
  full-context alignment and cached Unicode-safe visual rows. Keep saved/index/HEAD
  semantics explicit, preserve source-line position across view changes, and never
  mutate documents or perform filesystem/Git I/O in diff rendering.
  Cache syntax for each complete Before/After version with exact line-start bytes;
  only unchanged lines use syntax styles. Diff colors/word highlights take precedence,
  and theme changes reuse metadata without reparsing or document mutation.
  Diff tabs have separate file/staged identities and immutable snapshots; transfer
  the active model through Git state on tab switches, never into editable buffers.
  Commit save/stage-all requires explicit cancel-default confirmation when nothing
  is staged, guarded buffer saves, and worker-side repository/conflict/index checks.
  Commit composer wrapping/navigation/mouse mapping must share source byte rows.
- `src/edits.rs`: bounded targeted batches and ordered complete-document chunks against immutable snapshots; explicit finalization, exact anchors, overlap/grapheme validation, local result construction.
- `src/config.rs`: embedded defaults, YAML profiles, semantic theme colors.
- `src/backend.rs`: genai streaming/tool loop, provider usage/timing, budgets, timeouts, sanitized errors.
- `src/provider.rs`: validated provider endpoints, model discovery, exact genai targets.
- `src/credentials.rs`: environment/private-file secret resolution and storage.
- `src/live.rs`: async job lifecycle, snapshot validation, permission/state orchestration.
- `src/review.rs`: already-applied edit ranges, manual-edit rebasing, protected Keep/Undo state.
- `src/tools.rs`: exact-path/URL grants, sensitive exclusions, anchored file and prepared web capabilities.
- `src/web.rs`: permission-gated public HTTP(S) GETs, pinned/validated DNS, bounded UTF-8 responses and sanitized errors.
- `src/questions.rs`: validated question batches, local answer drafts, navigation and explicit batch confirmation; reuses Document editing without filesystem operations.
- `src/storage.rs`: private versioned recovery/session/permission records and recovery-picker metadata.
- `src/ui.rs`: rendering and layout; do not perform filesystem/network I/O here.
- `src/syntax.rs`: bundled Tree-sitter grammars/queries, source-preserving code-fence
  ranges, and per-tab background color caches. Colors never mutate documents;
  discard superseded work and preserve selection/diff precedence. Language overrides
  and caches remain in-memory; unsupported/oversized buffers remain editable.
- `src/lib.rs`: reusable modules for tests and future clients.
- `website/`: Astro/Starlight marketing and documentation site; `docs/` remains
  the canonical Markdown source and is copied at build time.

Keep document semantics independent of terminal rendering. Extract modules as
they acquire real complexity; do not create empty placeholder hierarchies.

## Conventions and safety

- Rust 2024, stable toolchain, `cargo fmt`, typed state, explicit errors.
- Register new agent modes in `AgentMode::ALL`; Shift+Tab and Ctrl+G share this order. Persist agent/mode pair changes together before updating application state.
- Cursor/selection offsets are UTF-8 bytes at grapheme boundaries.
- Display columns differ from byte/grapheme offsets; account for tabs and wide glyphs.
- Ordinary assistant text never mutates documents. A structured live Agent edit applies
  and saves automatically only after successful completion and snapshot validation.
- Validate base revision and original content before automatic application. Unnamed
  documents auto-save to private temporary backing files without acquiring a user
  filename; explicit Save As migrates to the real file for subsequent auto-saves.
- Automatic apply/save is transactional, one undoable edit, with disk-baseline checks.
  Failure must leave the editor and destination unchanged.
- Live pending edits are already on disk. Keep saves the current buffer including
  manual adjustments before clearing review state; failed saves preserve review.
  Review Undo saves
  a targeted reversal, checks original replacement content, and preserves manual edits.
- Rebase untouched review ranges after manual edits; protect overlapping edits from
  review Undo. Ordinary editor undo/redo remains unsaved until an explicit save
  (including Keep during live review).
- Live edit batches/chunks are staged only against the original snapshot and require
  explicit finalization plus successful overall completion. Invalid batches, truncation,
  cancellation, and timeout must discard the entire staged set. Chat and compaction
  must reject all edit tools locally. Capture output limits per request.
- Offline /demo and /rewrite remain unsaved mock previews; saving excludes them.
- Do not overwrite external changes or discard dirty content without confirmation.
- Network/provider integration must go behind a backend boundary and never block rendering.
- Agent tools must enforce permissions locally, not through prompt instructions.
- Web tools must obtain exact-URL permission before DNS/network access; reject private/non-public destinations and never forward provider credentials or follow unapproved redirects.
- File capabilities must not read content before approval; keep them anchored across permission waits.
- Chat mode is read-only. Agent mode may target the complete open document snapshot;
  current selections and pinned snapshots are important context, not edit boundaries.
- Cancellation must discard generated proposals and prevent late events mutating a new session/document.
- Tabs own stable UUIDs and in-run agent outcomes. The single live request captures
  its originating tab UUID; completion/failure/cancellation update only that tab,
  and edit application validates tab identity as well as snapshot revision/content.
  Tab indicators and collapsed Bot show per-tab status, not shared notifications.
  Leaving a visited successful completion acknowledges its tab badge as Idle,
  without clearing chat/review or changing the request outcome. Background Done
  remains until that tab is visited and left; running/error/cancelled are untouched.
- Question drafts stay local/in-memory until submission; batches require explicit summary confirmation. Confirmed answers are context, never file/network permission. Cancellation/timeout must close the questionnaire and discard unfinished drafts.
- Confirmed question/answer summaries belong before the ongoing agent message;
  rebase its job/selection indices on insertion so spinner, subsequent comments,
  usage and failure markers stay with the captured original agent/model.
- Keep/Undo uses dedicated modified shortcuts. Typing edits the live document;
  deleted diff rows and headers are never editable document positions.
- Compaction must reject tool calls, even if a provider returns them without declared tools.
- Session-content persistence is opt-in; never persist temporary grants or credentials.
- Recovery writes local state, not the original document; restoration is explicit.
  With recovery enabled, durable independent pre-edit checkpoints must succeed before
  auto-save and survive Keep/normal exit. Never persist credentials or temporary grants.
- Never log document contents, prompts, credentials, or authorization headers by default.
- Configuration examples must not contain secrets.
- Do not edit users' home-directory configuration as part of repository development.

## Required checks

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo run -- --check
python3 tests/terminal_smoke.py
python3 tests/release_pipeline.py
npm --prefix website ci
npm --prefix website run build
```

Add regression tests for bug fixes. Prioritize Unicode, data-loss prevention,
stale context/proposals, command parsing, terminal layouts, and terminal cleanup.
Use temporary directories for filesystem tests. Do not rely on network credentials.
The Unix PTY smoke tests require the debug binary (`cargo build` or `cargo run`).

## Documentation upkeep

Each feature change must update related tests, the implemented/planned status in
`MASTER.md`, and the corresponding user documentation in `docs/`. Update
`Masterplan.md` when architecture or milestone scope changes. Keep README links
and limitations accurate. Update this file when module boundaries or conventions change.

For keybinding changes, keep all surfaces synchronized in the same change:
- `docs/configuration.md`: action/description table, VS Code/Emacs profile tables,
  and global/pane/chat/tab/mouse bindings.
- `/keys` in `src/app.rs`: global, chat, resolved-profile, and available-YAML-action tables.
- `src/config.rs`: the action names, validator, and action descriptions must agree.
Add regression tests for resolved bindings and `/keys` output.
