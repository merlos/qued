# Qued functional specification

## Intent

Provide a keyboard- and mouse-friendly terminal editor for Markdown/plain text,
with an integrated assistant that applies and saves live Agent edits, then offers
inline Keep/Undo review. Chat mode remains read-only; offline mock previews are unsaved.
The application, executable, release archives, and configuration/state directories
are named `qued` (implemented).

Status: **Implemented** means present in the local prototype, **Partial** means
the stated subset exists, and **Planned** means not yet delivered.

| ID | Requirement | Status and acceptance contract |
|---|---|---|
| ED-001 | UTF-8 editing | Implemented: insert/delete/navigation/selection operate at grapheme boundaries. |
| ED-002 | Undo/redo | Implemented: live auto-apply/save and review Undo are transactional undoable edits; mock acceptance and replace-all are single undoable transactions; ordinary editor undo/redo does not auto-save; bounded snapshot history. |
| ED-003 | Familiar shortcuts | Partial: VS Code/Emacs-style subsets and YAML editor-action overrides; Ctrl+Space starts sticky arrow selection, selecting Up/Down extends to logical line boundaries; Ctrl+B wraps selected Markdown in bold (Emacs retains left without selection), Ctrl+K italicizes selection or deletes to line end/removes an already-empty editor line; formatting/deletion are undoable unsaved edits, prompt kill preserves newlines; no Emacs chords. |
| ED-004 | Mouse | Implemented: editor click/drag/wheel; live review block selection and clickable per-block Keep/Undo labels; explorer single/range/toggle selection, wheel scrolling, folder arrows, double-click opening and a right-click action menu; Enter opens selected entry. |
| ED-005 | Markdown/frontmatter | Partial: visible-source basic headings, emphasis, code, frontmatter colors; `*` list markers do not italicize item text (including indented lists), while explicit emphasis inside items remains styled; both opening and closing bold delimiters share the bold color, without styling following text; not a full parser. |
| ED-008 | Programming-language highlighting | Implemented: bundled Tree-sitter grammars/queries for Rust, C, C++, Go, Python, Java, C#, Ruby, PHP, Swift, Kotlin, JavaScript, JSX, TypeScript, TSX, HTML, CSS, Bash, Lua, SQL, JSON, YAML, TOML, XML, and Markdown labeled code fences. JSON property names use accent colors, distinct from green string values, including nested objects/arrays. Case-insensitive filename detection and per-tab `/language [auto\|plain\|list\|name]` overrides; background exact-snapshot caches discard stale work, track typing/paste/undo/redo and agent saves, preserve Unicode/source offsets and selection/review colors. Unknown languages/parser failures/buffers over 1 MiB fall back without affecting editing/saving. Whole-snapshot re-highlighting; incremental parsing/custom grammars/HTML embedded languages remain planned. Markdown prose styling remains ED-005; bot code blocks retain basic code colors. |
| ED-006 | Clipboard | Partial: shared internal copy/cut/paste in editor and agent prompt, mouse selection/copy of read-only message source, and terminal bracketed paste; OS clipboard pending. |
| ED-007 | Search/replace | Implemented: `/find` and undoable `/replace` all, via chat commands. |
| UI-001 | Responsive panes | Implemented: initial focus in the agent panel; at least 80/40 content columns when the available editor/bot region is >=124 columns, proportionally narrower with Files visible; side-by-side at terminal widths >=124 and stacked below that; borderless lighter editor/prompt/user-message surfaces in both themes, standard-background agent replies; prompt footer separated by a blank row when space permits, prompt/editor panel bottoms aligned side-by-side; Unicode-aware editor soft wrapping; minimum 30×10; consistently colored one-answer-per-line popups with shortcuts, arrows/Enter, and mouse selection. |
| UI-002 | Status | Implemented: empty editor/assistant headers; bottom bar shows filename/dirty marker before line/column and labeled severity colors, without focus/agent/model/theme; distinct green You/accent agent labels, matching agent color in the prompt footer, with animated activity beneath the responding agent's name and a full-cycle spinner smoothly cycling through rainbow colors while activity text stays muted; prompt panel includes agent Chat/Agent · provider:model, completed responses end with their captured original model (legacy unattributed responses remain unlabeled, mock explicitly offline). |
| UI-003 | Themes | Partial: embedded Mocha/daylight; runtime selection and startup config; custom palettes pending. |
| FILE-001 | Open/save | Implemented: open UTF-8, create missing paths, save explicitly; unnamed saves via command, Ctrl+S, or save-and-continue open an editable filename popup with cancellation and retryable errors; directory must exist. Multiple open documents are retained in tabs, with Ctrl+Tab/Ctrl+Shift+Tab navigation, Ctrl+PageDown/PageUp fallbacks, Alt+0/Alt+1–Alt+9 shortcuts, `/tab` commands, mouse selection, and a `+` control. |
| FILE-002 | Data-loss guards | Implemented: dirty confirmation, disk-baseline checks before save, no overwrite of another existing path, and explicit Yes/No/Save As confirmation when a saved file changes on disk; Yes is default. |
| FILE-005 | Close current tab shortcut | Implemented: global Ctrl+W closes the active tab from editor/chat/files in both profiles, with existing Save/Discard/Cancel protection for dirty or pending work; closing the last tab resets to an unnamed document. Emacs Cut uses Ctrl+X; YAML Ctrl+W overrides cannot shadow the global action. |
| FILE-003 | Explorer | Implemented: lazy expandable launch-rooted tree with retained in-run expansion, keyboard/mouse multi-selection, open-file accents, Git badges, refresh and right-click/Shift+F10 actions. Sidebar-only Ctrl+C/X/V file clipboard, Ctrl+D duplicate, F2 rename, Delete with Cancel-default permanent recursive confirmation, new file/folder creation. Exclusive destination creation, parent/descendant deduplication, symlink-parent/root boundaries, dirty/review/active-agent guards, open-tab move-path updates, background operations and explicit partial-batch failures. Copy/move of symlinks/special files and trash/filesystem undo remain unsupported; moves copy then remove sources, preserving permissions but not all metadata. |
| FILE-004 | Recovery | Implemented: private unsaved-text checkpoints and retained independent pre-agent-edit snapshots before auto-save when recovery is enabled; `/recover` opens a newest-first keyboard/mouse snapshot picker with identifier, age and document path; explicit restore/delete, restoration respects dirty confirmation and never writes the document. |
| GIT-001 | Source control sidebar | Implemented: Files/Git tabs, full launch-repository status including subfolder discovery, distinct-file counts, staged/unstaged sections including partially staged files and conflicts. Exact NUL-delimited paths/rename sources, keyboard/mouse file/selection/section stage/unstage; selected unsaved buffers require separate save. Read-only staged/unstaged/untracked diffs and binary summaries. Multiline in-memory staged-only commit with failed-draft retention and empty/conflict guards. Ctrl+Shift+G reveals Git; F6 cycles sidebar areas without replacing pane/document/agent shortcuts; contextual menus and commands. |
| GIT-002 | Branches and sync | Implemented: pinned branch/↓/↑/⟳ under both sidebar tabs, searchable local-branch switch/create and remote publish menus, upstream/ahead/behind and detached/in-progress state. Explicit fetch, fast-forward-only pull without autostash, non-force push, sync fetch→pull→push stopping on failure/divergence. Existing Git credentials/hooks/signing, noninteractive bounded timed background commands, local refresh roughly every three seconds while visible, no background fetch. Unsaved/review/agent guards and input lock for worktree-changing operations; captured tab UUID/revision protects clean-buffer reload with retained undo, deleted/unreadable buffers preserved. Hunk staging, stash/history/amend/discard/reset, conflict resolution, remote configuration, and multi/nested-repository management remain planned. |
| GIT-003 | Complete-file diff views | Implemented: immutable complete HEAD/index/saved-file versions, all unchanged context, inline old/new line numbers and paired Before/After views with aligned wrapping and shared scrolling, line/word highlights, change/add/remove counts and missing-final-newline indication. Auto uses side-by-side at 120 actual diff columns; explicit Side-by-side temporarily falls back below 60 columns without losing the in-run preference. `v` cycles modes; clickable `▤`/Shift+F10 menu includes optional Raw. Switching/resizing retains source-line location; initial first-change focus, `n`/`p` change navigation and full-file scrolling. Bounded background parsing/word comparisons; explicit binary/non-UTF-8/symlink/submodule/oversized summaries (1 MiB combined text / 20,000 combined lines), never truncated previews or document mutations. |
| CHAT-001 | Composer | Implemented: Enter submits the highlighted slash suggestion, Tab completes without submitting, Ctrl+J newline, Shift+Enter when supported, Ctrl+A/E move to logical line start/end and Ctrl+K deletes to line end without deleting the newline, soft-wrapped input, boundary-aware Up/Down prompt recall, scrollable history; grapheme-safe Shift+arrow/mouse prompt selection, shared clipboard copy/cut/paste and selection replacement, Ctrl+Shift+A select-all in prompt/clicked message, mouse selection/copy within read-only replies preserving Markdown source and logical newlines. |
| CHAT-002 | Commands | Implemented: local commands including `/version` for the build's package version, without user-message echoes, with errors above the prompt hints, cursor-prefix slash suggestions even before existing prompt text (completion preserves trailing arguments), keyboard/mouse guided provider and credential selection with visible text cursor and masked typing/paste, persisted agent/model/per-agent mode selection, configured/arbitrary and discovered models with case-insensitive substring search in the picker, background model-cache refresh whenever the model picker opens, live compaction and cancellation; discovery depends on provider model-list support. |
| CHAT-003 | Sessions | Implemented: optional private history persistence, list/resume-as-new/delete; no temporary grant or pending proposal restoration. |
| CHAT-004 | Live streaming/cancel | Implemented: genai multi-provider streaming on Tokio, bounded queues/budgets (100 generation rounds and 100 tool calls per prompt), animated activity states, universal Escape cancellation, 60-second connection/thirty-minute stream waits and a thirty-minute total deadline including permission/question waits, safe error messages; exhausted budgets never apply pending edits. |
| CHAT-005 | Markdown replies | Implemented: parser-backed, source-preserving colors for bot headings, bold/italic, inline/fenced code, links/images, quotes, and strikethrough; shared word-boundary wrapping across editor/review, prompt, messages, statistics, activity, model footers, errors and wizard instructions, with grapheme-safe splitting only for overlong words and source-preserving selection/mouse offsets; reparsing streamed fragments; submitted/system text stays plain; no URL/image fetching or language-specific code highlighting. |
| CTX-001 | Context | Implemented: selected-line indicator, automatic immutable selection snapshot in Chat mode, complete-document snapshot in Agent mode, explicit pinned context, stale warning, clear action. |
| AGENT-001 | Built-in agents | Implemented: pristine startup selects Planner in Agent mode; `/agents` opens a scrollable keyboard/mouse picker, `/agents <name>` selects directly; Shift+Tab cycles all loaded agent/mode pairs from either pane, visiting all registered modes before the next agent and wrapping; Ctrl+G cycles the current agent's modes using the same mode order; user selection saves atomically and is restored; selected Planner/Blogger/custom instructions are sent as the live system prompt. |
| AGENT-002 | Agent definitions | Implemented: one YAML-frontmatter Markdown file per built-in in `assets/agents/`, discovered and embedded at compile time in filename order, validated for nonempty list/instructions and unique valid names; the same Markdown parser handles runtime custom definitions; invalid custom files warn without dropping valid definitions. |
| AGENT-003 | Writing guidance | Implemented as model instructions: scoped/testable Planner plans; SEO-aware Blogger with publishing-schema-aware frontmatter for new complete posts, draft defaults and metadata preservation; prioritized, mode-aware Reviewer revisions/feedback. Shared operating contract covers untrusted context, local file/exact-URL permission, complete-document edits only when requested, and truthful tool/save claims; compaction remains persona-independent and tool-free. Output quality/frontmatter/facts are not programmatically guaranteed. |
| AGENT-004 | Agent questions | Implemented: live Chat/Agent `question` tool with 1–8 questions, 0–3 suggested options each plus automatic Other/custom input; keyboard/mouse Previous/Next and summary edits preserve drafts; single answers submit directly, batches send only after explicit summary confirmation; structured answers resume the backend without granting tools or editing documents. Unicode editing, bounded text, scrolling, captured requester/provider, Escape cancellation, timeout cleanup, no unfinished-draft persistence; no tools in compaction. |
| SAFE-001 | Agent edit lifecycle | Implemented: per-agent read-only Chat and full-document Agent modes; structured edits auto-apply/save only after successful completion and revision/original validation; unnamed documents use private temporary backing with normalized cross-platform path identity until explicit Save As, then subsequent auto-saves use the real file; ordinary response text cannot mutate the document. |
| SAFE-002 | Review | Implemented: editable unified inline diff with old/new line numbers, red removals, green additions, word highlights, full context or three-line collapsed context, cursor-driven block selection/highlighting, keyboard navigation, clickable per-block Keep/Undo labels and all-change commands; pending live edits already saved; manual overlap protection and untouched-range rebasing; auto-save failure leaves content unchanged. |
| SAFE-003 | Save semantics | Implemented: live Agent edits save the complete open document, including existing unsaved text, before review; Keep saves the current buffer including manual adjustments before confirming (even all-protected reviews), with failed saves preserving text/review; review Undo saves targeted reversal; external disk changes are never overwritten; mock previews remain excluded from saves. |
| SAFE-004 | Agent file permissions | Implemented: read/list ask-by-default; once/session/saved exact-path grants, revocation, sensitive exclusions, anchored capabilities and size limits; no shell/writes. |
| SAFE-005 | Web browsing tool | Implemented: `webfetch` in live Chat/Agent requests permission to browse each exact HTTP(S) URL before DNS/network access; once/session/saved grants; public addresses only, validated DNS pinned to the connection, no proxies/credentials/redirects; bounded 256 KiB UTF-8 text/HTML/JSON/XML and 30-second deadline; no JavaScript or automatic link/image fetching. |
| CFG-001 | YAML defaults and UI state | Implemented: embedded and YAML defaults, validated provider profiles, environment/private-file credential references, safe atomic updates and fallback warnings. Remembered agent, per-agent mode, model, sidebar visibility/width are stored separately in private versioned UI state. CLI overrides are pending. |
| DOC-001 | Documentation | Implemented: README, MASTER, Masterplan, AGENTS, user/config guides. |
| UI-004 | Document statistics | Implemented: bottom bar shows Unicode word and grapheme character counts and live UTF-8 buffer size in decimal b/KB/MB/GB; wraps on narrow terminals; unsaved text included, mock/diff rows excluded. |
| CHAT-006 | Usage metrics | Implemented: live response model footers show provider-reported input/output tokens summed across tool rounds and output tk/s over provider request time, excluding tool/permission waits; bottom bar keeps observed application-run input/output totals across `/new` and resume. Missing usage is unknown, partial known totals are lower bounds; opt-in sessions preserve per-response metrics without replaying them into run totals. |
| AGENT-005 | Bounded staged edits | Implemented: exact original/replacement batches with unique prefix/suffix or start/end insertion anchors, immutable-snapshot matching, overlap/grapheme/CRLF validation, up to 128 targeted changes; ordered complete-document chunks and small full-replacement fallback cannot mix with targeted batches. Explicit finalization plus successful completion required; truncation/invalid batches/cancellation discard the whole set; locally constructs one transactional undoable apply/save; existing snapshot and disk guards remain. |
| CFG-002 | Output budgets | Implemented: positive global `max_output_tokens` (32,768 default) and exact provider::model `model_output_limits`, captured per request for Chat/Agent/compaction; truncation errors show requested limit and remedies; no capability inference, silent clamp, or automatic retry. |
| UI-005 | Question continuation order | Implemented: confirmed question/answer summaries precede the ongoing agent response, including its pre-question comments; thinking resumes below summaries and subsequent streamed comments append there. Repeated question rounds preserve summary order; selection/hitbox indices, requester/model attribution, usage, cancellation markers, and opt-in session transcript ordering are preserved. |
| UI-006 | Collapsible sidebars | Implemented: the left sidebar spans the full terminal height with Files/Git header tabs and pinned Git controls; its top-right « and Bot top-left » collapse panes into clickable three-column rails, with one blank column on each side and reverse arrows at the top. Arrows match the original pane background. The collapsed Bot rail ends above full-width document status and messages. Visibility/Files width are remembered; Ctrl+\\ and Ctrl+Shift+B or `/bot [show|hide|toggle]` remain available in both profiles. Hidden content preserves tree/chat state, clears stale mouse targets and never receives focus; Tab skips hidden Bot. Each tab has its own in-run typed agent outcome and stable request ownership; collapsed Bot shows the current tab's symbol at the bottom. Working uses the shared 100ms rainbow spinner, permission/question waits are yellow, and Idle/Done (including mock)/Error/Cancelled are distinct from dirty markers and local notifications. Closing/reindexing tabs cannot transfer status or allow edits into another tab. Narrow terminals retain stacking; very short layouts clip statistics to preserve editor/prompt space. Hiding never cancels work or bypasses question/permission popups. |

UI-006 completion acknowledgement: leaving a visited tab resets its successful
Done/Done (mock) outcome to Idle, without clearing chat or review. Background
completions on unvisited tabs retain Done until visited and left; running, Error,
and Cancelled states are unchanged. Opening/creating another tab follows the same
rule; closing another tab or reselecting the active tab does not acknowledge it.

Terminal startup/edit/save/review/quit workflows and restoration are covered by
Unix PTY smoke tests in addition to the document/application/rendering tests.
Syntax integration tests quote command paths to preserve Windows separators,
spaces, and apostrophes, and verify opened/saved content before awaiting colors.

Git repository roots use canonical filesystem identity, matching open documents
across Windows separator, verbatim-prefix, and short-name aliases. Dirty staging
guards, save/stage-all confirmation, diff tab reuse, and clean-buffer branch
reloads retain their safety checks on Windows.

GIT-003 unchanged-context syntax is implemented: each complete Before/After
snapshot has independent, filename-detected, theme-independent syntax metadata
computed on the Git worker, including basic Markdown source styles and labeled
code fences. Wrapped inline and paired context rows use exact original byte
offsets (including Unicode/CRLF). Added/deleted colors and word emphasis retain
precedence; Raw, unknown languages, and fallback summaries remain unchanged.
Theme changes reuse tokens without reparsing or modifying documents.

### Git diff tabs and commit composer

Implemented: independent read-only `filename (diff)` tabs with retained snapshots/
scroll across tab switches, separate staged/unstaged identities, refreshed snapshots
on reopen, editable-file activation without closing previews, and normal tab close.
Commit attempts with no staged changes ask for cancel-default save/stage-all consent;
approved saves preserve disk guards, followed by bounded serialized staging and
commit with repository/conflict/index revalidation and failure/draft retention.
Commit text soft-wraps, grows to a sidebar bound, then scrolls; keyboard navigation,
selection and mouse mapping use Unicode-safe visual rows without changing message text.

## Command semantics

The command registry in `src/app.rs` drives help and completion. Paths are resolved
relative to the chat workspace; quote spaces. `/cd` changes the workspace, not the
already-open document path. `/save` with no path saves the current document; an
unnamed document prompts for a path in a popup. Opening or quitting with dirty text/pending
review requires save/discard/cancel. Saving-and-continuing saves current text;
discard affects only unsaved text and mock previews, not already-saved live edits.
Review state is cleared as the operation proceeds. Use `/changes undo` or `undo-all`
before leaving to reverse saved pending edits; `reject` aliases Undo.

`/demo` uppercases the attached snapshot, current selection, or full document.
`/rewrite` uses supplied replacement text. Neither invokes an LLM. A stale
attachment is rejected; a stale proposal cannot be applied.

Live mode is configured with `/connect` and selected by `/models`, direct
`/models <provider::model>`, or startup YAML `model`. Credentials resolve from the
environment or an explicitly selected private plaintext file. Only current
selections, pinned attachments, and approved tool results supplement the live
prompt/history.
Escape from either pane, `/cancel`, and Ctrl+C in chat without selected text discard unfinished generated proposals; model-facing
history commits only after success. `/compact` summarizes history without tools.
`/permissions` shows grants; `clear` revokes them. `/new`, `/cd`, `/resume` clear
temporary grants. `/recover` and `/sessions` manage private local records; resume
does not open the document and restore never writes it. See `docs/live-ai.md`.

## Release boundary

The main AI workflow now exists through genai, with mock mode retained. This is
still an early prototype: provider-account compatibility, stronger terminal/signal
testing, OS clipboard, full Markdown parsing, wrapping/indent controls, custom
themes/key chords, and large-file latency remain unfinished. Native unsigned
release archives and checksums are automated for Linux x86-64, Linux ARM64/AArch64,
Windows x86-64, Intel macOS, and Apple Silicon macOS; publishing reuses an existing
release for a tag and replaces matching artifacts, or creates it if missing. Each
release also prepares an architecture-aware caur-compatible Arch source bundle.
Signing, notarization, and live caur repository publication remain separate release
steps. The marketing site and
searchable Markdown documentation are automatically deployed to GitHub Pages.
