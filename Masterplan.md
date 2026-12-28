# Qued architecture and delivery roadmap

## Product decisions

- Rust terminal application with multiple open UTF-8 documents represented as tabs.
- Ctrl+W closes the current tab globally with dirty/pending-work confirmation;
  closing the last tab leaves an unnamed document. Emacs Cut uses Ctrl+X.
- Application, executable, release archive, and configuration/state directory name: `qued`.
- Default theme: Catppuccin-inspired Mocha; contrasting daylight theme.
- Preserve Markdown syntax in the editor; this is not a rich-text preview.
- VS Code-style live Agent workflow: validated structured edits apply and save before
  editable inline Keep/Undo review. Chat is read-only; mock previews remain unsaved.
- Keep mock mode as default; use `genai` for many providers behind one async boundary.
- OpenCode is an interaction reference, not a bundled dependency or a promise of parity.

## Current architecture

`main` owns CLI and terminal lifecycle. Crossterm events enter `App`, which applies
document or command actions. Ratatui renders application state. `Document` owns
text, grapheme-safe byte offsets, snapshots, saved/disk baselines, and revisions.
`Config` loads defaulted YAML settings and editor-action bindings. The UI handles
screen-column calculations independently of document byte offsets.
`syntax` owns bundled Tree-sitter grammar/query selection and per-tab, in-memory
background highlighting caches. Each stable tab owns its language override and
at most one worker; superseded work is cancelled and discarded before the newest
snapshot is parsed. The event loop polls completed colors, and the UI overlays
byte-range styles without changing source/selection/history/save semantics.
Markdown labeled code fences reuse the supported programming grammars while
prose retains the basic source styling. Buffers over 1 MiB are not highlighted.
`edits` validates bounded targeted batches against immutable snapshots and assembles
ordered complete-document chunks. Backend staging requires explicit finalization
and successful overall completion before the existing snapshot/checkpoint/apply/save
path runs. Output budgets are captured globally/per exact model at request start.
Editor/review, composer, and message rendering share source-preserving word-wrap
row calculations in `app`; editor tabs retain logical-line stops while prompt
and message tabs use visual-row stops. Words wider than the pane fall back to
grapheme-safe splitting. Selection and mouse mapping use the same row boundaries.

The implementation uses substantive modules instead of empty placeholder folders.
It uses `String` plus bounded snapshots rather than a rope; measure large-file
latency before switching storage. `backend` runs genai streaming and tool rounds
on Tokio, communicating through bounded channels with `live` orchestration.
`provider` validates endpoint profiles and creates exact genai targets; `credentials`
resolves environment and private-file references without exposing keys.
`tools` prepares anchored filesystem capabilities before permission waits, without
reading text and prepares exact-URL web capabilities without DNS/network access.
`web` performs approved, bounded public HTTP(S) GETs with validated/pinned DNS,
no credentials/proxies/redirects, and sanitized failures. `storage` handles private
recovery/session/grant records outside the renderer. `review` owns current edit
ranges and manual-edit rebasing/protection;
`Document::replace_and_save` commits editor changes only after a successful save.
Never call providers inside rendering or synchronous key handling.

### Invariants

1. Editing offsets are UTF-8 grapheme boundaries.
2. Dirty state compares content to the saved baseline, not just a boolean toggle.
3. Attachments capture exact text and document revision.
4. Agent requests hold complete document snapshots; completed structured edits must
   match revision/original before application.
5. Live application is one undoable, transactional auto-save. Keep saves current
   manual adjustments before clearing review state; failed saves preserve review;
   review Undo saves a targeted reversal and preserves later manual edits.
6. Saves check external disk changes. Live saves include all current text; offline
   mock previews remain excluded. Unnamed documents use private temporary backing until
   explicit Save As switches subsequent auto-saves to the user's file.
7. Dirty open/quit operations require explicit confirmation.
8. Mock mode makes no network calls; Chat mode sends explicit context, while Agent
   mode deliberately sends the open document snapshot plus approved tool results.
9. File permissions are local/exact-path and cannot be overridden by agent prompts.
   Browsing likewise requires local exact-URL approval before DNS or HTTP requests.
10. Partial/cancelled/failed turns never apply generated edits or commit model-facing history.
11. Recovery never writes the original document; session-content persistence is opt-in.
    Enabled recovery requires durable pre-edit checkpoints before auto-save, retained
    across Keep/exit. Pending live edits are already visible to external applications.

## Milestones

### 0. Specification and risk prototypes — initial decisions complete

The draft is normalized in `MASTER.md`. Unicode, narrow/wide rendering, paste,
proposal safety, and save-baseline behavior have automated coverage. Broader
terminal modifier-key compatibility still needs testing on real terminals.

### 1. Foundation — implemented

Cargo project, terminal restoration, state/event dispatch, responsive panes,
focus, status, tests, embedded settings, and contributor documentation.

### 2. Reliable local editor — substantially implemented

Editing/navigation, grapheme selection, mouse, bounded undo/redo, bracketed paste,
open/save safeguards, newline preservation, and command-based search/replace.

Bundled programming-language highlighting is implemented for 25 modes, with
filename detection and per-tab `/language` overrides. Whole changed snapshots
are highlighted off the rendering thread; incremental parsing remains planned.

Remaining: OS clipboard, full Markdown prose parsing, wrapping/indent controls,
large-file performance, broader filesystem metadata preservation and live change notices.

### 3. Navigation/customization — sidebar implementation complete

Source control shares the full-height left sidebar as Files/Git tabs.
`git` owns typed repository snapshots, NUL-delimited exact-path status parsing,
serialized background Git CLI commands, diff snapshots, contextual keyboard/mouse
actions, menus and the in-memory commit draft. `ui` renders both views and their
pinned branch/pull/push/sync strip without I/O; `main` polls completions.
The launch-directory repository is the single target, including full status
from subfolders. The first version provides file/selection/section stage/unstage,
staged-only commits, local branch switch/create, remote publish, explicit fetch,
fast-forward-only pull, non-force push, and fetch→pull→push sync stopping on failure.
Local status refreshes while visible; remote fetch is never automatic.
Worktree-changing commands require saved buffers and completed agent/review work
and block input. Captured UUID/revision disk snapshots reload only unchanged saved
tabs, retaining prior text in undo; removed/unreadable files remain buffered.
Existing Git credentials/hooks/signing are reused without credential persistence
or interactive prompts. Output and per-command execution time are bounded.
F6 navigates sidebar areas; existing pane/document/agent shortcuts are unchanged.
Next: hunk staging, stash/history/amend, explicit discard, conflict resolution,
remote configuration, and multi/nested-repository management.

`git_diff` now owns complete immutable versions, bounded line/word comparisons,
logical change alignment and cached source-preserving visual rows. Git workers
read HEAD/index blobs and saved files before constructing the model; rendering
never performs Git/filesystem I/O. Inline and paired Before/After views expose all
context, with Auto based on actual diff-pane width, explicit in-run view choices,
change navigation and source-line-preserving resize/mode changes. Raw is optional.
Binary, link/submodule, and oversized versions produce explicit summaries.

Complete Git versions also own independent syntax tokens and original line-start
byte offsets, prepared on the existing Git worker. Context rendering reuses
`syntax::style_at`; basic Markdown source styles are cached separately and code-fence
tokens take precedence. Theme colors are resolved at draw time without reparsing.
Only unchanged lines receive syntax styles; diff foregrounds/word highlights stay
dominant on changed lines, and Raw/fallback views remain untouched.

Diff previews are now in-run read-only tabs keyed by repository file and staged/
unstaged version. The active snapshot lives in Git state; switching transfers it
to/from the owning tab without cloning complete versions. Editable buffers remain
separate. Git mutation does not rewrite old snapshots; reopening refreshes a tab.
Commit attempts with no staged changes offer explicit, cancel-default save/stage-all
confirmation. Approved saves use each buffer's disk guards; a serialized worker
rechecks repository/conflict/index state, stages current changes, then commits.
Failures retain the draft and completed saves/staging. The commit composer shares
source-preserving visual wrapping and Unicode mouse mapping with chat, grows within
a sidebar bound, and scrolls at the bound without inserting soft-wrap newlines.

Explorer, workspace commands, two themes, two editing profiles, custom editor
bindings, and cheatsheet. The explorer is now a persistent launch-rooted left sidebar
with keyboard/mouse toggle and resizing, open-file accents, Git status badges, and
lazy inline folder expansion, multi-selection and keyboard/mouse file management.
The explorer module owns the visible tree, separate file clipboard, context menu,
name/delete prompts and anchored filesystem operations. Recursive effects run on a
worker thread, with the event loop polling completion and temporarily blocking input
to protect open documents. Copy/move uses exclusive creation and copy-before-remove;
dirty/review and active-agent guards protect editor state and successful moves rebase
tab paths. Deletion is explicit, permanent and Cancel-default. Symlink copy/move,
trash/filesystem undo and full metadata preservation remain future improvements.
Both panes start visible. Files spans the full terminal height outside the vertical
tabs/content/status layout. Top-corner «/» controls collapse panes to clickable
three-column rails with one blank column on either side of the symbols, using
the original pane background. The sidebar header offers Files/Git tabs. The Bot rail
ends with the editor/content region, above the full-width document status and
messages, leaving these rows free of toggle buttons.
Ctrl+Shift+B and `/bot` toggle Bot without losing prompt/history or cancelling
generation. Each tab owns a stable UUID and typed in-run agent outcome; the single
live request captures its originating tab UUID. Tab indicators and collapsed Bot's
bottom indicator share rendering, with Bot showing only the current tab's status.
Working uses the existing spinner/hue cycle; permission/question waits are yellow.
Completion/failure/cancellation update the originating tab even after reindexing,
and leaving a visited successfully completed tab acknowledges its badge by resetting
it to Idle. Background completions keep Done until that tab is visited and left;
running/error/cancelled states and the underlying response/review remain unchanged,
and snapshot application also checks tab identity to reject cross-tab edits.
Conversation/prompt and the one-request limit remain shared; per-tab conversations
and concurrent agents are not part of this change. Hidden content releases editor
space and clears stale hitboxes; overlays remain independent of visibility.
Agent, per-agent mode, model, file sidebar visibility/width and bot visibility are
remembered in private versioned UI state; YAML remains configuration/default state.
Remaining: custom theme files, key-sequence support, comprehensive key validation,
hot reload, richer configuration merging and nested-repo refresh.

Shift+Tab rotates the loaded agent list crossed with the central `AgentMode::ALL`
order, visiting every mode before advancing agents. Custom agents join automatically;
new modes register in that shared order, also used by Ctrl+G. Agent/mode preferences
commit in one config save before changing application state; pane focus stays unchanged.
Built-in agents each have a YAML-frontmatter Markdown file in `assets/agents/`.
`build.rs` discovers and embeds every `.md` file in filename order, watching for
edits/additions/removals. Numbered filenames preserve Planner/Blogger ordering.
The same parser handles runtime custom Markdown files appended after the built-ins.
Built-in personas now carry mode-aware editorial guidance: Planner acceptance
criteria, Blogger search intent and schema-aware draft frontmatter, and prioritized
Reviewer feedback/revisions. `live` composes a shared operating contract and active
mode ahead of persona guidance; compaction uses a separate tool-free prompt. Prompt
regressions and local provider fixtures check delivery and boundaries, not model
compliance or SEO outcomes. Permissions and transactional edits remain local controls.
The `question` tool pauses the live backend on a typed request/reply channel while
`questions` owns validated batches and in-memory drafts. The application/UI handles
grapheme-safe custom input, Previous/Next navigation, and editable batch summaries;
only a submitted single answer or explicitly confirmed batch returns structured
answers. Drafts are excluded from checkpoints; cancellation closes the pending
reply and discards edits. The thirty-minute turn deadline includes question waits.

### 4. Mock chat/context — basic implementation complete

Composer, slash suggestions, scrollback, agent registry, session reset,
selection/document snapshots, and local mock edit demonstrations.
Prompt selection uses grapheme-safe byte offsets with keyboard/mouse editing and
the editor's shared internal clipboard. Rendered chat rows map back to sanitized
message source for read-only mouse selection/copy, preserving logical newlines
and Markdown while excluding headings, activity and model footers.
The editor/prompt/submitted messages use lighter borderless theme surfaces; the
prompt identifies agent/model, and response footers use per-message model metadata
captured at response creation and preserved by optional session persistence.
Live response footers also preserve provider-reported input/output usage across
tool rounds and output throughput over provider request time. Application-run usage
totals and live Unicode document statistics appear in a wrapping bottom status bar.
Recovery selection uses a newest-first keyboard/mouse popup, with storage preparing
snapshot metadata before rendering and restoration retaining dirty-document guards.
Chat reply rendering now uses `pulldown-cmark` source offsets for Markdown colors,
including streamed fragments and nested styles across Unicode-aware soft wraps.
The editor's existing lightweight source highlighting remains separate; neither
renderer performs link/image fetching or language-specific code highlighting.

Live streaming/tool integration, context budgets and optional persistent sessions
have now been added. Argument completion and broader chat-interaction parity remain.

### 5. Safe edit review — local workflow implemented

Offline deterministic proposals retain explicit acceptance and save exclusion.
Live edits now use an editable unified inline diff with red removals, green additions,
old/new line numbers, word highlights, context expansion/collapse, and Keep/Undo
navigation. Application and reversal save transactionally; manual changes outside
pending hunks rebase them, while overlapping edits are protected from review Undo.
Generation still rejects stale snapshots. Review does not delay saving or require Git.

### 6. Live AI and permissions — core implementation delivered

1. Define `Backend` request, streamed event, cancellation, model and error contracts.
2. Move effects off the terminal event loop using Tokio and bounded queues.
3. Add deterministic streaming/error/tool mocks and reconnection tests.
4. Use genai for multiple native/provider-compatible protocols and environment credentials.
5. Give each agent a persisted read-only Chat mode and full-document Agent mode.
6. Define and validate exact targeted `propose_edits` batches and ordered
   `propose_document_chunk` output against immutable snapshots. Keep `propose_edit`
   for small complete replacements; all formats require explicit `finalize_edits`
   and successful completion before one transactional apply/save. Bound counts and
   sizes, reject ambiguous/overlapping edits and incomplete/truncated turns.
7. Introduce read/list tools with canonical paths, symlink checks, size/text limits,
   sensitive-file exclusions and scoped permission prompts.
8. Add allow-once/session/persistent/deny plus saved-grant review and revocation.
9. Do not grant shell execution, deletion, or arbitrary write tools. Qued alone
   applies/saves a validated complete-document edit to the open file or private
   temporary backing for an unnamed document.
10. Add guided provider connection, endpoint-bound credentials, model discovery and
    selection, compaction, cancellation and sanitized provider failures.
11. Add simple public-web fetching with exact-URL browsing permission before network
    access, bounded text results, pinned public DNS answers, and no redirects/credentials.

The request/event contracts, Tokio jobs, bounded queues, structured proposal loop,
permissions/grant revocation, tool capability limits, provider setup/model discovery,
model selection and compaction
are implemented. Local HTTP/SSE provider fixtures exercise the real genai adapter
without credentials. Remaining: more provider-account testing, usage reporting,
automatic reconnect semantics and granular grant revocation.

Gate: mock/provider tests prove agents cannot read unapproved files, silently send
unattached document text, overwrite newer user/disk edits, or auto-save incomplete
results. Review Undo must preserve later manual edits and pre-edit checkpoints must
survive clean exit when recovery is enabled.

An optional OpenCode V2 HTTP adapter requires a separate authenticated discovery
and compatibility spike. Its experimental API surface must not be assumed stable,
and its tools must not bypass Qued review or local permissions.

### 7. Release hardening — recovery/persistence implemented; remainder planned

Recovery, opt-in session persistence/deletion, local privacy modes, and unsigned
GitHub Release archives for Linux x86-64 and ARM64/AArch64, Windows x86-64, Intel
macOS, and Apple Silicon macOS are implemented or in the release matrix. Dual-architecture
caur Arch source bundles are prepared from the Linux artifacts. Remaining: signed/notarized
artifacts, live caur repository publication and consumer verification, clipboard support,
large-file benchmarks, supported-terminal matrix,
broader signal/terminal compatibility, accessibility and complete release coverage.
Unix shutdown signals now checkpoint interrupted work and restore terminal state.
The Astro/Starlight marketing and documentation site deploys independently to
GitHub Pages, with repository `docs/` Markdown kept as its canonical content.

Gate: a new user can install, configure a provider, edit, attach context, approve
reads, request/review a revision, undo it, save, and recover interrupted work using
only the user documentation.

## Testing strategy

Run formatting, Clippy with warnings denied, unit/integration-style module tests,
and startup checks. Add property tests for edit/undo invariants, fixture/snapshot
tests for rendering and Markdown, mock HTTP tests for live backends, and PTY tests
for terminal lifecycle (initial Unix PTY workflows are implemented in
`tests/terminal_smoke.py`). Filesystem tests must use isolated temporary directories.

## Known tradeoffs

- Snapshot history is simple and safe but can be expensive for large documents;
  currently capped at 100 edits and 32 MiB of undo text.
- Save replaces a file after baseline checks; it is not an OS-wide file-locking
  protocol, and hard-link/ACL/xattr preservation is not guaranteed.
- Current highlighting is lexical/basic, not semantically complete Markdown.
- Provider compatibility varies; library support is not account-level validation.
- Local state is private plaintext, not encrypted. Recovery can miss the latest
  uncheckpointed second of input, and disk failures are warnings rather than guarantees.
- Filesystem permissions are application-level capabilities, not an OS-wide sandbox.

Keep this roadmap and `MASTER.md` synchronized as milestones become complete.
