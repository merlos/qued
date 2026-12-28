"""Unix PTY smoke tests. Run after `cargo build`: python3 tests/terminal_smoke.py."""

import fcntl
import os
from pathlib import Path
import pty
import select
import struct
import subprocess
import tempfile
import termios
import time
import unittest
import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import codecs
import re
import unicodedata

ROOT = Path(__file__).resolve().parents[1]
BINARY = ROOT / "target" / "debug" / "qued"
DISAMBIGUATE_ESCAPE_CODES = 0b0001


def has_disambiguate_escape_codes(output):
    """Check the Kitty keyboard protocol bitmask, not one exact flag combination."""
    return any(
        int(match.group(1)) & DISAMBIGUATE_ESCAPE_CODES
        for match in re.finditer(rb"\x1b\[>(\d+)u", output)
    )


class TerminalApp:
    def __init__(self, document, config, width=140, height=40, extra_env=None, backend=b"mock", start_in_editor=True, working_directory=None):
        self.master, self.slave = pty.openpty()
        fcntl.ioctl(self.slave, termios.TIOCSWINSZ, struct.pack("HHHH", height, width, 0, 0))
        self.original_attrs = termios.tcgetattr(self.slave)
        env = dict(os.environ, TERM="xterm-256color", XDG_CONFIG_HOME=str(config), XDG_STATE_HOME=str(config.parent / "state"))
        env.update(extra_env or {})

        def attach_terminal():
            os.setsid()
            fcntl.ioctl(0, termios.TIOCSCTTY, 0)

        self.process = subprocess.Popen(
            [str(BINARY)] + ([str(document)] if document is not None else []),
            stdin=self.slave, stdout=self.slave,
            stderr=self.slave, env=env, cwd=working_directory or ROOT, preexec_fn=attach_terminal,
        )
        self.output = bytearray()
        self.screen = [[" " for _ in range(width)] for _ in range(height)]
        self.screen_row = self.screen_col = 0
        self.screen_pending = ""
        self.decoder = codecs.getincrementaldecoder("utf-8")("replace")
        try:
            self.wait_for(backend)
            if not has_disambiguate_escape_codes(self.output):
                raise AssertionError(
                    "Editor did not enable enhanced keyboard reporting "
                    "(DISAMBIGUATE_ESCAPE_CODES flag missing)"
                )
        except BaseException:
            self.close()
            raise
        # Most legacy workflows begin by editing a document. Startup itself now
        # focuses the agent panel; keep those tests explicit about their setup.
        if start_in_editor:
            os.write(self.master, b"\t")

    def feed(self, data):
        """Minimal VT cursor/screen tracking: Ratatui emits diffs, not full text lines."""
        self.output.extend(data)
        self.screen_pending += self.decoder.decode(data)
        text = self.screen_pending
        index = 0
        while index < len(text):
            char = text[index]
            if char == "\x1b":
                if index + 1 >= len(text):
                    break
                if text[index + 1] == "[":
                    match = re.match(r"\x1b\[([0-9;?>]*)([A-Za-z~])", text[index:])
                    if not match:
                        break
                    parameters, command = match.groups()
                    values = [int(p or "0") for p in parameters.lstrip("?>").split(";")]
                    if command in "Hf":
                        self.screen_row = max(0, (values[0] or 1) - 1)
                        self.screen_col = max(0, ((values[1] if len(values) > 1 else 1) or 1) - 1)
                    elif command == "J" and values[0] in (2, 3):
                        self.screen = [[" " for _ in row] for row in self.screen]
                    index += match.end()
                    continue
                index += 2
                continue
            index += 1
            if char == "\r":
                self.screen_col = 0
            elif char == "\n":
                self.screen_row += 1
            elif not char.isprintable():
                continue
            elif unicodedata.combining(char):
                continue
            else:
                if 0 <= self.screen_row < len(self.screen) and 0 <= self.screen_col < len(self.screen[0]):
                    self.screen[self.screen_row][self.screen_col] = char
                self.screen_col += 2 if unicodedata.east_asian_width(char) in ("W", "F") else 1
        self.screen_pending = text[index:]

    def wait_for(self, needle, timeout=5):
        deadline = time.monotonic() + timeout
        start = len(self.output)
        while time.monotonic() < deadline:
            if needle in self.output[start:]:
                return
            visible = " ".join(" ".join("".join(row) for row in self.screen).split())
            if len(self.output) > start and needle.decode() in visible:
                return
            ready, _, _ = select.select([self.master], [], [], 0.1)
            if ready:
                self.feed(os.read(self.master, 65536))
            if self.process.poll() is not None:
                break
        raise AssertionError(f"Terminal did not render {needle!r}: {bytes(self.output[-2000:])!r}")

    def send(self, keys, rendered=None):
        os.write(self.master, keys)
        if rendered:
            self.wait_for(rendered)

    def wait_for_cell(self, column, row, symbol, timeout=5):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if self.screen[row][column] == symbol:
                return
            ready, _, _ = select.select([self.master], [], [], 0.1)
            if ready:
                self.feed(os.read(self.master, 65536))
            if self.process.poll() is not None:
                break
        raise AssertionError(f"Cell ({column}, {row}) did not render {symbol!r}")

    def finish(self):
        self.process.wait(timeout=5)
        if self.process.returncode != 0:
            raise AssertionError(f"Editor exited with {self.process.returncode}")
        if termios.tcgetattr(self.slave) != self.original_attrs:
            raise AssertionError("Terminal attributes were not restored")

    def close(self):
        if self.process.poll() is None:
            self.process.kill()
            self.process.wait()
        os.close(self.master)
        os.close(self.slave)


class KeyboardEnhancementTests(unittest.TestCase):
    def test_disambiguation_flag_accepts_any_valid_flag_combination(self):
        for flags in (1, 3, 7, 9):
            with self.subTest(flags=flags):
                self.assertTrue(has_disambiguate_escape_codes(f"\x1b[>{flags}u".encode()))

    def test_disambiguation_flag_rejects_missing_or_unrelated_flags(self):
        for output in (b"", b"\x1b[>2u", b"\x1b[?1u", b"\x1b[>0u"):
            with self.subTest(output=output):
                self.assertFalse(has_disambiguate_escape_codes(output))


class SmokeTests(unittest.TestCase):
    def test_git_full_file_context_and_automatic_side_by_side(self):
        with tempfile.TemporaryDirectory(prefix="qued-full-diff-") as directory:
            root = Path(directory)
            workspace = root / "repo"
            workspace.mkdir()
            def git(*args):
                return subprocess.check_output(["git", "-C", str(workspace), *args], stderr=subprocess.PIPE).decode().strip()
            git("init", "-b", "main")
            git("config", "user.name", "Test")
            git("config", "user.email", "test@example.invalid")
            git("config", "commit.gpgsign", "false")
            git("config", "core.hooksPath", str(root / "no-hooks"))
            doc = workspace / "note.md"
            original = "".join(f"original line {i}\n" for i in range(60))
            doc.write_text(original)
            git("add", ".")
            git("commit", "-m", "base")
            saved = original.replace("original line 20", "revised line 20").replace("original line 40", "revised line 40")
            doc.write_text(saved)
            app = TerminalApp(doc, root / "config", width=200, working_directory=workspace)
            self.addCleanup(app.close)
            app.send(b"\x1b[103;6u", b"M note.md")
            app.send(b"\x1b[B\x1b[B\r", b"read-only")
            app.wait_for(b"note.md (diff)")
            app.wait_for(b"Auto: Inline")  # Actual diff pane, not terminal width.
            app.send(b"\x1b[H", b"original line 0")
            app.send(b"\x1b[F", b"original line 59")
            app.send(b"\x1b[98;6u", b"Auto: Side-by-side")  # Collapse Bot, widening diff.
            app.send(b"\x1b[H", b"original line 0")
            app.send(b"n", b"Change 1 of 2")
            app.send(b"n", b"Change 2 of 2")
            app.send(b"p", b"Change 1 of 2")
            app.send(b"\x1b[5;5~", b"revised line 20")  # Ctrl+PageUp: editable tab.
            app.send(b"\x1b[6;5~", b"Change 1 of 2")  # Diff retained across tab switches.
            self.assertEqual(doc.read_text(), saved)
            self.assertTrue(git("status", "--porcelain").startswith("M") or git("status", "--porcelain").startswith(" M"))
            app.send(b"\x1b", b"Space")
            app.send(b"\x11")
            app.finish()

    def test_git_commit_with_nothing_staged_asks_before_saving_and_staging(self):
        with tempfile.TemporaryDirectory(prefix="qued-confirm-commit-") as directory:
            root = Path(directory)
            workspace = root / "repo"
            workspace.mkdir()
            def git(*args):
                return subprocess.check_output(["git", "-C", str(workspace), *args], stderr=subprocess.PIPE).decode().strip()
            git("init", "-b", "main")
            git("config", "user.name", "Test")
            git("config", "user.email", "test@example.invalid")
            git("config", "commit.gpgsign", "false")
            git("config", "core.hooksPath", str(root / "no-hooks"))
            doc = workspace / "note.md"
            doc.write_text("base\n")
            git("add", ".")
            git("commit", "-m", "base")
            unopened = workspace / "other.md"
            unopened.write_text("unopened\n")
            app = TerminalApp(doc, root / "config", working_directory=workspace)
            self.addCleanup(app.close)
            app.send(b"\x1b[200~local \x1b[201~", b"local")
            app.send(b"\x1b[103;6u", b"? other.md")
            app.send(b"\x1b[17~")  # F6: commit composer
            message = "Commit with explicit consent\n\nBody wraps without changing the submitted message."
            app.send(b"\x1b[200~" + message.encode() + b"\x1b[201~", b"Commit with")
            app.send(b"\x1b[13;5u", b"Save & stage all?")
            self.assertEqual(doc.read_text(), "base\n")
            self.assertEqual(git("diff", "--cached"), "")
            app.send(b"\r")  # Cancel, selected by default.
            app.send(b"\x1b[13;5u", b"Save & stage all?")
            app.send(b"\x1b[B\r", b"Staging all and committing complete")
            self.assertEqual(doc.read_text(), "local base\n")
            self.assertEqual(git("show", "HEAD:other.md"), "unopened")
            self.assertEqual(git("log", "-1", "--format=%B"), message)
            self.assertEqual(git("status", "--porcelain"), "")
            app.send(b"\x11")
            app.finish()

    def test_git_keyboard_diff_stage_unstage_commit_and_create_branch(self):
        with tempfile.TemporaryDirectory(prefix="qued-git-") as directory:
            root = Path(directory)
            workspace = root / "repo"
            workspace.mkdir()
            def git(*args):
                return subprocess.check_output(
                    ["git", "-C", str(workspace), *args],
                    stderr=subprocess.PIPE,
                ).decode().strip()
            git("init", "-b", "main")
            git("config", "user.name", "Test")
            git("config", "user.email", "test@example.invalid")
            git("config", "commit.gpgsign", "false")
            git("config", "core.hooksPath", str(root / "no-hooks"))
            doc = workspace / "note.md"
            doc.write_text("saved Unicode 界\n", encoding="utf-8")
            app = TerminalApp(doc, root / "config", working_directory=workspace)
            self.addCleanup(app.close)
            app.send(b"\x1b[103;6u", b"? note.md")  # Ctrl+Shift+G; wait for initial status
            app.send(b"\x1b[B\x1b[B\r", b"read-only")
            app.send(b"v", b"Inline")
            app.send(b"v", b"Side-by-side")
            app.send(b"v", b"Auto:")
            app.send(b"X\x1b", b"Space")  # Diff typing is ignored; Escape restores Git focus.
            app.send(b" ", b"Staging complete")
            app.send(b"\x1b[A ", b"Unstaging complete")
            self.assertTrue(git("status", "--porcelain").startswith("??"))
            app.send(b"\x1b[B ", b"Staging complete")
            app.send(b"\x1b[17~")  # F6: list -> commit composer
            app.send(b"\x1b[200~First commit\n\nBody\x1b[201~", b"First commit")
            app.send(b"\x1b[13;5u", b"Committing complete")  # Ctrl+Enter
            self.assertEqual(git("log", "-1", "--format=%B"), "First commit\n\nBody")
            self.assertEqual(git("status", "--porcelain"), "")
            self.assertEqual(doc.read_text(), "saved Unicode 界\n")
            app.send(b"\x1b[17~\r", b"Create branch")  # F6 -> controls; branch menu
            app.send(b"\r", b"Create and switch branch")
            app.send(b"feature\r", b"Switching branch complete")
            self.assertEqual(git("branch", "--show-current"), "feature")
            app.send(b"\x11")
            app.finish()

    def test_sidebar_toggles_preserve_prompt_and_restore_visibility(self):
        with tempfile.TemporaryDirectory(prefix="qued-sidebars-") as directory:
            root = Path(directory)
            doc = root / "draft.md"
            doc.write_text("")
            config = root / "config"
            app = TerminalApp(doc, config, start_in_editor=False)
            self.addCleanup(app.close)
            self.assertEqual(app.screen[0][27], "«")
            app.send("draft 界".encode(), "draft 界".encode())
            app.send(b"\x1b[98;6u", "«".encode())  # Ctrl+Shift+B
            self.assertFalse(json.loads((root / "state/qued/ui-state.json").read_text())["bot_visible"])
            app.send(b"editor\x13", b"Saved")
            self.assertEqual(doc.read_text(), "editor")
            app.send(b"\x1b[98;6u", b"draft")
            app.send(b"\x1b[97;6u/bot hide\r", "«".encode())  # Replace prompt with command
            # Files has a top-right control and a full-height clickable collapsed rail.
            app.send(b"\x1b[<0;28;1M\x1b[<0;28;1m", "» draft.md".encode())
            self.assertEqual(app.screen[0][1], "»")
            app.send(b"\x1b[<0;1;20M\x1b[<0;1;20m", b"Files")
            self.assertEqual(app.screen[0][27], "«")
            app.send(b"\x11")
            app.finish()
            restarted = TerminalApp(doc, config, backend="«".encode(), start_in_editor=False)
            self.addCleanup(restarted.close)
            restarted.wait_for_cell(138, 37, "○")
            self.assertEqual(restarted.screen[1][-2], "«")
            self.assertEqual(restarted.screen[37][-2], "○")
            self.assertNotEqual(restarted.screen[-1][-2], "○")
            self.assertEqual(restarted.screen[0][27], "«")
            restarted.send(b"\x1b[98;6u", b"mock")
            restarted.send(b"\x11")
            restarted.finish()

    def test_ctrl_w_closes_tabs_with_dirty_confirmation_and_keeps_app_running(self):
        with tempfile.TemporaryDirectory(prefix="qued-close-tab-") as directory:
            doc, app = self.launch(directory)
            app.send(b"\x14", b"Untitled")  # Ctrl+T
            app.send("unsaved 界".encode() + b"\x17", b"Confirm")  # Ctrl+W
            app.send(b"c")  # Cancel
            app.send(b"\x17", b"Confirm")
            app.send(b"d", b"draft.md")  # Discard only the active unnamed tab
            self.assertEqual(doc.read_text(), "")
            app.send(b"\x17", b"Untitled")  # Last tab becomes a fresh unnamed document
            app.send(b"\x11")
            app.finish()

    def test_launch_root_tree_duplicate_rename_and_confirmed_delete(self):
        with tempfile.TemporaryDirectory(prefix="qued-files-") as directory:
            root = Path(directory)
            workspace = root / "workspace"
            folder = workspace / "folder"
            folder.mkdir(parents=True)
            original = folder / "nested.md"
            original.write_text("saved Unicode 界\n", encoding="utf-8")
            app = TerminalApp(None, root / "config", start_in_editor=False, working_directory=workspace)
            self.addCleanup(app.close)
            app.send(b"\x1b[101;6u", b"folder")  # Ctrl+Shift+E
            app.send(b"\x1b[C", b"nested.md")  # expand in place
            app.send(b"\x1b[C\x04", b"nested copy.md")  # enter children; Ctrl+D
            duplicate = folder / "nested copy.md"
            self.assertEqual(duplicate.read_text(), original.read_text())
            app.send(b"\x1b[12~", b"Rename")  # F2
            app.send(b"\x1b[200~renamed.md\x1b[201~\r", b"File operation completed")
            renamed = folder / "renamed.md"
            self.assertTrue(renamed.exists())
            self.assertFalse(duplicate.exists())
            app.send(b"\x1b[3~", b"Delete permanently")
            app.send(b"\r")  # Cancel is the default
            app.send(b"\x1b[3~", b"Delete permanently")
            self.assertTrue(renamed.exists())
            app.send(b"y", b"File operation completed")
            self.assertFalse(renamed.exists())
            self.assertEqual(original.read_text(), "saved Unicode 界\n")
            app.send(b"\x11")
            app.finish()

    def test_editor_mark_formatting_and_empty_line_kill(self):
        with tempfile.TemporaryDirectory(prefix="qued-formatting-") as directory:
            doc, app = self.launch(directory)
            app.send("界e\u0301\rsecond\rlast".encode(), b"last")
            # Legacy NUL Ctrl+Space marks at the cursor; plain Up selects to start.
            app.send(b"\x01\x1b[C\x00\x1b[A\x02", b"**l**ast")
            # Enhanced Ctrl+Space, then Down, selects to end of the logical line.
            app.send(b"\x01\x1b[32;5u\x1b[B\x0b", b"***l**ast*")
            # No selection: first kill content, then remove the empty final line.
            app.send(b"\x01\x0b\x0b\x13", b"Saved")
            app.send(b"\x11")
            app.finish()
            self.assertEqual(doc.read_text(), "界e\u0301\nsecond")

    def test_pristine_startup_focuses_planner_in_agent_mode(self):
        with tempfile.TemporaryDirectory(prefix="qued-pristine-") as directory:
            root = Path(directory)
            doc = root / "draft.md"
            doc.write_text("")
            app = TerminalApp(doc, root / "config", start_in_editor=False)
            self.addCleanup(app.close)
            visible = " ".join(" ".join("".join(row) for row in app.screen).split())
            self.assertIn("Planner Agent · mock", visible)
            app.send(b"/mode chat\r", b"CHAT mode selected")
            app.send(b"\x11")
            app.finish()

    def test_prompt_selection_shares_clipboard_with_editor_without_submitting_paste(self):
        with tempfile.TemporaryDirectory(prefix="qued-prompt-clipboard-") as directory:
            doc, app = self.launch(directory)
            app.send(b"\tfirst\x0asecond", b"second")
            # Enhanced Ctrl+Shift+A selects the entire multiline prompt.
            app.send(b"\x1b[97;6u\x03", b"Copied to Qued's internal clipboard")
            app.send(b"\x18\x16\t\x16\x13", b"Saved")
            app.send(b"\x11")
            app.finish()
            self.assertEqual(doc.read_text(), "first\nsecond")

    def test_agent_reply_mouse_selection_copies_into_editor(self):
        with tempfile.TemporaryDirectory(prefix="qued-reply-clipboard-") as directory:
            doc, app = self.launch(directory)
            app.send(b"\thello\r", b"replacement.")
            body = next((row, "".join(line).index("Planner is selected."))
                        for row, line in enumerate(app.screen)
                        if "Planner is selected." in "".join(line))
            row, column = body
            # SGR mouse coordinates are one-based; drag over the first word.
            app.send(f"\x1b[<0;{column + 1};{row + 1}M\x1b[<32;{column + 8};{row + 1}M\x1b[<0;{column + 8};{row + 1}m".encode())
            app.send(b"\x03", b"Copied to Qued's internal clipboard")
            app.send(b"\t\x16\x13", b"Saved")
            app.send(b"\x11")
            app.finish()
            self.assertEqual(doc.read_text(), "Planner")

    def test_shift_tab_rotates_agent_mode_pairs_and_restores_saved_pair(self):
        with tempfile.TemporaryDirectory(prefix="qued-rotation-") as directory:
            root = Path(directory)
            doc, app = self.launch(directory)
            app.send(b"\t/agents Blogger\r", b"Agent selected and remembered: Blogger")
            app.send(b"/mode chat\r", b"CHAT mode selected")
            app.send(b"\x1b[Z", b"Blogger Agent")
            # Additional built-in Markdown files automatically extend the cycle.
            builtin_count = len(list((ROOT / "assets/agents").glob("*.md")))
            for _ in range(builtin_count * 2 - 2):
                app.send(b"\x1b[Z", b"mode selected and remembered")
            app.send(b"\x1b[Z", b"Blogger Chat")
            # The shortcut also rotates from the editor without moving focus or typing.
            app.send(b"\t\x1b[Z", b"Blogger Agent")
            saved = (root / "state/qued/ui-state.json").read_text()
            self.assertIn('"last_agent":"Blogger"', saved)
            self.assertIn('"Blogger":"agent"', saved)
            app.send(b"\x11")
            app.finish()
            self.assertEqual(doc.read_text(), "")
            restarted = TerminalApp(doc, root / "config")
            self.addCleanup(restarted.close)
            restarted.send(b"\t", b"Blogger Agent")
            restarted.send(b"\x11")
            restarted.finish()

    def skip_test_shift_tab_custom_agents_join_rotation_and_failed_save_keeps_pair(self):
        with tempfile.TemporaryDirectory(prefix="qued-custom-rotation-") as directory:
            root = Path(directory)
            doc, app = self.launch(directory)
            app.send(b"\t/agents Blogger\r", b"Agent selected and remembered: Blogger")
            app.send(b"/mode agent\r", b"AGENT mode selected")
            # Fail the next atomic preferences save at an agent boundary.
            saved = root / "state/qued/ui-state.json"
            saved.parent.mkdir(parents=True, exist_ok=True)
            if not saved.exists():
                saved.write_text('{"schema_version":1,"last_agent":"Blogger","agent_modes":{"Blogger":"agent"}}')
            original = saved.read_text()
            backup = root / "saved-ui-state.json"
            saved.rename(backup)
            saved.symlink_to(backup)
            app.send(b"/mode chat\r", b"Could not remember mode")
            visible = "\n".join("".join(row) for row in app.screen)
            self.assertIn("Blogger", visible)
            self.assertEqual(backup.read_text(), original)
            app.send(b"\x11")
            app.finish()
            self.assertEqual(doc.read_text(), "")

    def test_agent_picker_and_prompt_control_line_keys(self):
        with tempfile.TemporaryDirectory(prefix="qued-picker-prompt-") as directory:
            doc, app = self.launch(directory)
            app.send(b"\t/agents\r", b"Which agent do you want to use?")
            app.send(b"\x1b[B\r", b"Agent selected and remembered: Blogger")
            saved = (Path(directory) / "state/qued/ui-state.json").read_text()
            self.assertIn('"last_agent":"Blogger"', saved)
            app.send(b"first\x0asecond\x01\x0bkept\x05!\r", b"replacement.")
            visible = "\n".join("".join(row) for row in app.screen)
            self.assertIn("first", visible)
            self.assertIn("kept!", visible)
            self.assertNotIn("second", visible)
            app.send(b"\x11")
            app.finish()
            self.assertEqual(doc.read_text(), "")

    def launch(self, directory, width=140):
        doc = Path(directory) / "draft.md"
        doc.write_text("", encoding="utf-8")
        app = TerminalApp(doc, Path(directory) / "config", width=width)
        self.addCleanup(app.close)
        return doc, app

    def test_unnamed_save_popup_from_completion_and_control_s(self):
        for trigger in (b"\t/sa\r", b"\x13"):
            with self.subTest(trigger=trigger), tempfile.TemporaryDirectory(prefix="qued-save-prompt-") as directory:
                root = Path(directory)
                destination = root / "draft 界 name.md"
                app = TerminalApp(None, root / "config")
                self.addCleanup(app.close)
                app.send(b"hello" + trigger, b"Save document")
                app.send(b"\r", b"Enter a filename")
                self.assertFalse(destination.exists())
                app.send(b"\x1b[200~" + str(destination).encode() + b"\x1b[201~\r", b"Saved")
                self.assertEqual(destination.read_text(), "hello")
                app.send(b"\x11")
                app.finish()

    def test_type_save_exit_restores_terminal(self):
        with tempfile.TemporaryDirectory(prefix="qued-smoke-") as directory:
            doc, app = self.launch(directory)
            app.send(b"hello\rworld\x13", b"Saved")
            app.send(b"\x11")
            app.finish()
            self.assertEqual(doc.read_text(), "hello\nworld")

    def test_mock_review_accept_undo_and_save(self):
        with tempfile.TemporaryDirectory(prefix="qued-smoke-") as directory:
            doc, app = self.launch(directory, width=80)
            app.send(b"hello\t/demo\r", b"MOCK PREVIEW: Change 1 of 1")
            app.send(b"\x1b[13;5u", b"Proposal accepted")
            app.send(b"\x13", b"Saved")
            self.assertEqual(doc.read_text(), "HELLO")
            app.send(b"\t\x1a", b"hello")
            app.send(b"\x13\x11")
            app.finish()
            self.assertEqual(doc.read_text(), "hello")

    def test_dirty_quit_cancel_and_discard(self):
        with tempfile.TemporaryDirectory(prefix="qued-smoke-") as directory:
            doc, app = self.launch(directory)
            app.send(b"unsaved\x11", b"Confirm")
            app.send(b"c")
            app.send(b"\x11", b"Confirm")
            app.send(b"d")
            app.finish()
            self.assertEqual(doc.read_text(), "")

    def test_selected_agent_and_model_are_restored_after_restart(self):
        with tempfile.TemporaryDirectory(prefix="qued-preferences-") as directory:
            root = Path(directory)
            doc = root / "draft.md"
            doc.write_text("")
            config = root / "config"
            app = TerminalApp(doc, config)
            self.addCleanup(app.close)
            app.send(b"\t/agents Blogger\r", b"Blogger")
            app.send(b"/mode agent\r", b"AGENT mode selected")
            visible = "\n".join("".join(row) for row in app.screen)
            self.assertNotIn("you:", visible)
            self.assertNotIn("/mode agent", visible)
            self.assertIn("draft.md ○ ×", "".join(app.screen[0]))
            self.assertEqual("".join(app.screen[-2][29:]).strip(), "draft.md · 1:1 · 0 words · 0 chars · 0 b · Tokens in 0 out 0")
            app.send(b"/models ollama::remembered\r", b"Model selected and remembered")
            saved = (root / "state/qued/ui-state.json").read_text()
            self.assertIn('"last_agent":"Blogger"', saved)
            self.assertIn('"Blogger":"agent"', saved)
            self.assertIn('"last_model":"ollama::remembered"', saved)
            app.send(b"\x11")
            app.finish()

            restarted = TerminalApp(doc, config, backend=b"ollama:remembered")
            self.addCleanup(restarted.close)
            restarted.send(b"\t", "Blogger Agent · ollama:remembered".encode())
            self.assertNotIn("Blogger", "".join(restarted.screen[-2]))
            self.assertNotIn("Agent", "".join(restarted.screen[0]))
            self.assertEqual("".join(restarted.screen[-2][29:]).strip(), "draft.md · 1:1 · 0 words · 0 chars · 0 b · Tokens in 0 out 0")
            self.assertNotIn("ollama::remembered", "".join(restarted.screen[-2]))
            visible = "\n".join("".join(row) for row in restarted.screen)
            self.assertIn("Blogger Agent · ollama:remembered", visible)
            restarted.send(b"\x11")
            restarted.finish()


class FakeProvider:
    """Exercises genai's real HTTP/SSE adapter against a local fixture server."""

    def __init__(self, read_path, deny=False, operation="read_file", questions=None, responses=None):
        self.requests = []
        self.read_path = str(read_path)
        self.deny = deny
        self.operation = operation
        self.questions = questions
        self.responses = responses
        owner = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def handle(self):
                try:
                    super().handle()
                except (BrokenPipeError, ConnectionResetError):
                    pass  # Cancellation intentionally closes in-flight SSE connections.

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                owner.requests.append(body)
                turn = len(owner.requests)
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Connection", "close")
                self.end_headers()

                def chunk(delta, finish=None):
                    data = {"id": "local-test", "object": "chat.completion.chunk", "model": "test", "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]}
                    self.wfile.write(("data: " + json.dumps(data) + "\n\n").encode())
                    self.wfile.flush()

                if owner.responses is not None:
                    response = owner.responses[turn - 1] if turn <= len(owner.responses) else {"content": "Done"}
                    if gate := response.get("gate"):
                        gate.wait(timeout=5)
                    calls = response.get("tools", [])
                    if calls:
                        if response.get("content"):
                            chunk({"role": "assistant", "content": response["content"]})
                        chunk({"role": "assistant", "tool_calls": [
                            {"index": index, "id": f"call-{turn}-{index}", "type": "function", "function": {"name": call["name"], "arguments": json.dumps(call.get("arguments", {}))}}
                            for index, call in enumerate(calls)
                        ]})
                    else:
                        chunk({"role": "assistant", "content": response.get("content", "Done")})
                    chunk({}, response.get("finish", "tool_calls" if calls else "stop"))
                elif turn == 1 or (turn == 2 and not owner.deny):
                    name = owner.operation if turn == 1 else "propose_edit"
                    arguments = {"url" if owner.operation == "webfetch" else "path": owner.read_path} if turn == 1 else {"replacement": "HELLO"}
                    if turn == 1 and owner.operation == "question":
                        arguments = {"questions": owner.questions}
                    if turn == 2 and "propose_edit" not in [tool["function"]["name"] for tool in body.get("tools", [])]:
                        name = "read_file"
                        arguments = {"path": owner.read_path}
                    calls = [{"index": 0, "id": f"call-{turn}", "type": "function", "function": {"name": name, "arguments": json.dumps(arguments)}}]
                    if turn == 2 and name == "propose_edit":
                        calls.append({"index": 1, "id": f"finalize-{turn}", "type": "function", "function": {"name": "finalize_edits", "arguments": "{}"}})
                    chunk({"role": "assistant", "tool_calls": calls})
                    chunk({}, "tool_calls")
                else:
                    chunk({"role": "assistant", "content": "Review " if not owner.deny else "Access "})
                    chunk({"content": "ready" if not owner.deny else "denied"})
                    chunk({}, "stop")
                usage = {"id": "local-test", "object": "chat.completion.chunk", "choices": [], "usage": {"prompt_tokens": 100 * turn, "completion_tokens": 10 * turn, "total_tokens": 110 * turn}}
                self.wfile.write(("data: " + json.dumps(usage) + "\n\n").encode())
                self.wfile.write(b"data: [DONE]\n\n")
                self.wfile.flush()

            def do_GET(self):
                if self.path == "/v1/models":
                    self.send_response(200)
                    self.send_header("Content-Type", "application/json")
                    self.send_header("Connection", "close")
                    self.end_headers()
                    self.wfile.write(json.dumps({"object": "list", "data": [{"id": "test", "object": "model"}]}).encode())
                else:
                    self.send_response(404)
                    self.end_headers()

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()
        self.endpoint = f"http://127.0.0.1:{self.server.server_port}/v1/"

    def close(self):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()


class LiveSmokeTests(unittest.TestCase):
    def test_collapsed_bot_animates_and_finishes_without_cancelling_response(self):
        gate = threading.Event()
        with tempfile.TemporaryDirectory(prefix="qued-collapsed-bot-") as directory:
            doc, provider, app = self.launch_edit_fixture(
                directory, [{"content": "Completed response", "gate": gate}], mode="chat"
            )
            self.addCleanup(gate.set)
            app.send(b"Explain\r", b"Thinking")
            app.send(b"\x1b[98;6u", "«".encode())
            glyphs = set()
            for _ in range(6):
                app.wait_for("«".encode())
                glyphs.update(c for c in "".join(app.screen[37]) if "\u2800" <= c <= "\u28ff")
            self.assertGreater(len(glyphs), 1, "collapsed spinner must animate")
            gate.set()
            app.wait_for("✓".encode())
            app.wait_for_cell(138, 37, "✓")
            self.assertEqual(app.screen[37][-2], "✓")
            app.send(b"\x1b[98;6u", b"Completed response")
            # Leaving the visited completed tab acknowledges its badge.
            app.send(b"\x14", b"Untitled")  # Ctrl+T
            app.wait_for_cell(39, 0, "○")
            app.send(b"\x1b[9;6u")  # Ctrl+Shift+Tab back to the original document
            app.send(b"\x1b[98;6u", "«".encode())
            app.wait_for_cell(138, 37, "○")
            self.assertEqual(len(provider.requests), 1)
            self.assertEqual(doc.read_text(), "one\nmiddle\ntwo\n")
            app.send(b"\x11")
            app.finish()

    def launch_edit_fixture(self, directory, responses, mode="agent"):
        root = Path(directory)
        doc = root / "draft.md"
        doc.write_text("one\nmiddle\ntwo\n")
        config = root / "config"
        (config / "qued").mkdir(parents=True)
        (config / "qued/config.yaml").write_text(
            f"model: genai_1::test\nagent_modes:\n  Planner: {mode}\n"
            "max_output_tokens: 16384\nmodel_output_limits:\n  genai_1::test: 12288\n"
        )
        provider = FakeProvider(root / "unused", responses=responses)
        self.addCleanup(provider.close)
        app = TerminalApp(doc, config, extra_env={"GENAI_1_ENDPOINT": provider.endpoint, "GENAI_1_API_KEY": "local-test-placeholder"}, backend=b"genai_1::test", start_in_editor=False)
        self.addCleanup(app.close)
        return doc, provider, app

    @staticmethod
    def edit_batch(original="one", replacement="ONE"):
        return {"tools": [{"name": "propose_edits", "arguments": {"edits": [{"original": original, "replacement": replacement}]}}]}

    def test_targeted_batches_finalize_then_keep_saves_manual_adjustments(self):
        responses = [
            self.edit_batch(),
            self.edit_batch("two", "TWO"),
            {"tools": [{"name": "finalize_edits"}]},
            {"content": "Review ready"},
        ]
        with tempfile.TemporaryDirectory(prefix="qued-batches-") as directory:
            doc, provider, app = self.launch_edit_fixture(directory, responses)
            app.send(b"Revise the first and last lines.\r", b"SAVED")
            self.assertEqual(doc.read_text(), "ONE\nmiddle\nTWO\n")
            self.assertEqual(len(provider.requests), 4)
            first = provider.requests[0]
            self.assertEqual(first.get("max_tokens", first.get("max_completion_tokens")), 12288)
            names = [tool["function"]["name"] for tool in first["tools"]]
            self.assertIn("propose_edits", names)
            self.assertIn("finalize_edits", names)
            # The cursor starts in the first change: delete a letter, then add text.
            app.send(b"\t\x1b[3~\x05\x1b[200~ More.\x1b[201~", b"More.")
            self.assertEqual(doc.read_text(), "ONE\nmiddle\nTWO\n")
            app.send(b"\t/changes keep-all\r", b"Changes kept")
            self.assertEqual(doc.read_text(), "NE More.\nmiddle\nTWO\n")
            app.send(b"\x11")
            app.finish()

    def test_truncated_or_invalid_edit_turns_never_apply_partial_batches(self):
        finalize = {"tools": [{"name": "finalize_edits"}]}
        cases = [
            ([dict(self.edit_batch(), finish="length")], b"configured output limit"),
            ([self.edit_batch(), {"content": "incomplete", "finish": "length"}], b"configured output limit"),
            ([self.edit_batch(), finalize, {"content": "incomplete", "finish": "length"}], b"configured output limit"),
            ([self.edit_batch(), {"content": "Done"}], b"not finalized"),
            ([self.edit_batch(), self.edit_batch("one", "again")], b"overlap"),
            ([self.edit_batch(), finalize, self.edit_batch("two", "TWO")], b"already finalized"),
            ([{"tools": [{"name": "propose_edits", "arguments": {"edits": [{"original": "missing", "replacement": "bad"}]}}]}], b"not found"),
        ]
        for responses, error in cases:
            with self.subTest(error=error, responses=responses), tempfile.TemporaryDirectory(prefix="qued-truncation-") as directory:
                doc, provider, app = self.launch_edit_fixture(directory, responses)
                app.send(b"Revise this document.\r", error)
                self.assertEqual(doc.read_text(), "one\nmiddle\ntwo\n")
                if error == b"configured output limit":
                    self.assertIn(b"12288 tokens", app.output)
                self.assertNotIn(b"+ ONE", app.output)
                app.send(b"\x11")
                app.finish()

    def test_edit_tools_are_rejected_in_chat_and_compaction_even_if_returned(self):
        for compact in (False, True):
            with self.subTest(compact=compact), tempfile.TemporaryDirectory(prefix="qued-readonly-edits-") as directory:
                doc, provider, app = self.launch_edit_fixture(directory, [self.edit_batch()], mode="chat")
                app.send(b"/compact\r" if compact else b"Review this.\r", b"tool calls during compaction" if compact else b"editing is unavailable")
                names = [tool["function"]["name"] for tool in provider.requests[0].get("tools", [])]
                self.assertNotIn("propose_edits", names)
                self.assertNotIn("finalize_edits", names)
                self.assertEqual(doc.read_text(), "one\nmiddle\ntwo\n")
                app.send(b"\x11")
                app.finish()

    def test_complete_document_chunks_are_joined_once_and_saved_transactionally(self):
        responses = [
            {"tools": [{"name": "propose_document_chunk", "arguments": {"text": "New first line\n"}}]},
            {"tools": [{"name": "propose_document_chunk", "arguments": {"text": "New last line 界\n"}}]},
            {"tools": [{"name": "finalize_edits"}]},
            {"content": "Review ready"},
        ]
        with tempfile.TemporaryDirectory(prefix="qued-document-chunks-") as directory:
            doc, provider, app = self.launch_edit_fixture(directory, responses)
            app.send(b"Rewrite this document.\r", b"SAVED")
            self.assertEqual(doc.read_text(), "New first line\nNew last line 界\n")
            app.send(b"/changes undo-all\r", b"Changes undone")
            self.assertEqual(doc.read_text(), "one\nmiddle\ntwo\n")
            app.send(b"\x11")
            app.finish()

    def test_cancellation_discards_staged_batches_and_finalized_edits(self):
        for finalized in (False, True):
            gate = threading.Event()
            responses = [self.edit_batch()]
            if finalized:
                responses.append({"tools": [{"name": "finalize_edits"}]})
            responses.append({"content": "Review ready", "gate": gate})
            with self.subTest(finalized=finalized), tempfile.TemporaryDirectory(prefix="qued-cancel-batches-") as directory:
                doc, provider, app = self.launch_edit_fixture(directory, responses)
                self.addCleanup(gate.set)
                app.send(b"Revise this.\r", b"Preparing edit...")
                app.send(b"\x1b", b"Cancelled")
                gate.set()
                self.assertEqual(doc.read_text(), "one\nmiddle\ntwo\n")
                app.send(b"\x11")
                app.finish()

    def test_external_changes_block_finalized_batches_without_overwriting_disk(self):
        gate = threading.Event()
        first = self.edit_batch()
        first["tools"].append({"name": "finalize_edits"})
        with tempfile.TemporaryDirectory(prefix="qued-batch-disk-conflict-") as directory:
            doc, provider, app = self.launch_edit_fixture(directory, [first, {"content": "Review ready", "gate": gate}])
            self.addCleanup(gate.set)
            app.send(b"Revise this.\r", b"Preparing edit...")
            doc.write_text("external change")
            gate.set()
            app.wait_for(b"Agent edit not applied or saved")
            self.assertEqual(doc.read_text(), "external change")
            self.assertNotIn(b"+ ONE", app.output)
            app.send(b"\x11")
            app.finish()

    def test_question_answer_precedes_thinking_and_all_agent_comments(self):
        gate = threading.Event()
        responses = [
            {"content": "Intro before question.", "tools": [{
                "name": "question", "arguments": {"questions": [{
                    "question": "Which tone?", "options": [{"label": "Formal"}]
                }]}
            }]},
            {"content": "\nFollow-up comment.", "gate": gate},
        ]
        with tempfile.TemporaryDirectory(prefix="qued-question-order-") as directory:
            doc, provider, app = self.launch_edit_fixture(directory, responses, mode="chat")
            self.addCleanup(gate.set)
            app.send(b"Ask me about the tone.\r", b"Question 1 of 1")
            app.send(b"1")
            app.wait_for(b"Intro before question.")
            visible = "\n".join("".join(row) for row in app.screen)
            self.assertLess(visible.index("Which tone?"), visible.index("Formal"))
            self.assertLess(visible.index("Formal"), visible.index("Thinking..."))
            self.assertIn("Intro before question.", visible)
            self.assertLess(visible.index("Thinking..."), visible.index("Intro before question."))
            gate.set()
            app.wait_for(b"Agent finished")
            visible = "\n".join("".join(row) for row in app.screen)
            self.assertLess(visible.index("Formal"), visible.index("Intro before question."))
            self.assertLess(visible.index("Intro before question."), visible.index("Follow-up comment."))
            self.assertEqual(visible.count("Intro before question."), 1)
            self.assertEqual(doc.read_text(), "one\nmiddle\ntwo\n")
            app.send(b"\x11")
            app.finish()

    def launch_question_fixture(self, directory, questions, mode="chat", edit=False, persist=False):
        root = Path(directory)
        doc = root / "draft.md"
        doc.write_text("original document")
        config = root / "config"
        (config / "qued").mkdir(parents=True)
        (config / "qued/config.yaml").write_text(
            f"model: genai_1::test\nagent_modes:\n  Planner: {mode}\npersist_sessions: {str(persist).lower()}\n"
        )
        provider = FakeProvider(root / "unused", deny=not edit, operation="question", questions=questions)
        self.addCleanup(provider.close)
        app = TerminalApp(doc, config, extra_env={"GENAI_1_ENDPOINT": provider.endpoint, "GENAI_1_API_KEY": "local-test-placeholder"}, backend=b"genai_1::test", start_in_editor=False)
        self.addCleanup(app.close)
        return root, doc, provider, app

    def test_question_batch_custom_answer_back_navigation_and_confirmation(self):
        questions = [
            {"question": "Which tone?", "header": "Tone", "options": [{"label": "Formal"}, {"label": "Friendly"}, {"label": "Concise"}]},
            {"question": "Who is the audience?", "header": "Audience", "options": [{"label": "Beginners"}, {"label": "Experts"}]},
        ]
        with tempfile.TemporaryDirectory(prefix="qued-question-batch-") as directory:
            _root, doc, provider, app = self.launch_question_fixture(directory, questions)
            app.send(b"Ask before writing.\r", b"Question 1 of 2")
            self.assertIn("question", [tool["function"]["name"] for tool in provider.requests[0]["tools"]])
            app.send(b"1", b"Question 2 of 2")
            app.send(b"3")
            answer = "界 writers\nwith examples"
            app.send(b"\x1b[200~" + answer.encode() + b"\x1b[201~", b"with examples")
            app.send(b"\r", b"Nothing is sent until confirmation.")
            self.assertEqual(len(provider.requests), 1)
            self.assertEqual(doc.read_text(), "original document")
            # Confirm is initially highlighted. Go back to the first answer and revise it.
            app.send(b"\x1b[A\x1b[A\r", b"Question 1 of 2")
            app.send(b"2", b"Question 2 of 2")
            app.send(b"\r", b"Nothing is sent until confirmation.")
            self.assertEqual(len(provider.requests), 1)
            app.send(b"\r", b"Agent finished")
            result = json.loads(provider.requests[1]["messages"][-1]["content"])["result"]["answers"]
            self.assertEqual(result[0]["answer"], "Friendly")
            self.assertEqual(result[0]["option_index"], 1)
            self.assertEqual(result[1]["answer"], answer)
            self.assertNotIn("option_index", result[1])
            self.assertEqual(doc.read_text(), "original document")
            app.send(b"\x11")
            app.finish()

    def test_single_open_question_submits_custom_answer_then_agent_can_edit(self):
        with tempfile.TemporaryDirectory(prefix="qued-question-single-") as directory:
            _root, doc, provider, app = self.launch_question_fixture(
                directory, [{"question": "What should the draft say?", "options": []}], mode="agent", edit=True
            )
            app.send(b"Ask me, then revise the document.\r", b"Question 1 of 1")
            app.send(b"1")
            app.send(b"\x1b[200~Hello writers\x1b[201~", b"Hello writers")
            app.send(b"\r", b"SAVED")
            result = json.loads(provider.requests[1]["messages"][-1]["content"])["result"]["answers"]
            self.assertEqual(result[0]["answer"], "Hello writers")
            self.assertEqual(doc.read_text(), "HELLO")
            app.send(b"/changes keep-all\r", b"Changes kept")
            app.send(b"\x11")
            app.finish()

    def test_question_cancellation_never_sends_or_persists_unconfirmed_drafts(self):
        questions = [
            {"question": "First question?", "options": [{"label": "Suggested"}]},
            {"question": "Second question?", "options": [{"label": "Suggested"}]},
        ]
        with tempfile.TemporaryDirectory(prefix="qued-question-cancel-") as directory:
            root, doc, provider, app = self.launch_question_fixture(directory, questions, persist=True)
            app.send(b"Ask questions first.\r", b"Question 1 of 2")
            app.send(b"2")
            app.send(b"\x1b[200~UNCONFIRMED_PRIVATE_DRAFT\x1b[201~", b"UNCONFIRMED_PRIVATE_DRAFT")
            app.send(b"\x1b", b"Cancelled")
            app.send(b"\x11")
            app.finish()
            self.assertEqual(len(provider.requests), 1)
            self.assertEqual(doc.read_text(), "original document")
            for path in (root / "state").rglob("*.json"):
                self.assertNotIn("UNCONFIRMED_PRIVATE_DRAFT", path.read_text())

    def test_invalid_question_options_return_an_error_without_opening_the_dialog(self):
        questions = [{"question": "Too many?", "options": [{"label": str(index)} for index in range(4)]}]
        with tempfile.TemporaryDirectory(prefix="qued-question-invalid-") as directory:
            _root, doc, provider, app = self.launch_question_fixture(directory, questions)
            app.send(b"Ask a question.\r", b"Agent finished")
            self.assertNotIn(b"Agent questions", app.output)
            error = json.loads(provider.requests[1]["messages"][-1]["content"])["error"]
            self.assertIn("at most 3", error)
            self.assertEqual(doc.read_text(), "original document")
            app.send(b"\x11")
            app.finish()

    def test_blogger_system_guidance_reaches_provider_with_chat_and_agent_contracts(self):
        for mode in ("chat", "agent"):
            with self.subTest(mode=mode), tempfile.TemporaryDirectory(prefix="qued-blogger-prompt-") as directory:
                root = Path(directory)
                doc = root / "post.md"
                original = "---\ntitle: Existing draft\ndraft: true\ncustom: keep\n---\n\nOriginal article.\n"
                doc.write_text(original)
                note = root / "note.md"
                note.write_text("NOT_APPROVED")
                config = root / "config"
                (config / "qued").mkdir(parents=True)
                (config / "qued/config.yaml").write_text("model: genai_1::test\n")
                provider = FakeProvider(note, deny=True)
                self.addCleanup(provider.close)
                app = TerminalApp(doc, config, extra_env={"GENAI_1_ENDPOINT": provider.endpoint, "GENAI_1_API_KEY": "local-test-placeholder"}, backend=b"genai_1::test", start_in_editor=False)
                self.addCleanup(app.close)
                app.send(b"/agents Blogger\r", b"Agent selected and remembered: Blogger")
                app.send(f"/mode {mode}\r".encode(), f"{mode.upper()} mode selected".encode())
                app.send(b"Review this blog's metadata and structure.\r", b"Agent file permission")
                messages = provider.requests[0]["messages"]
                system = "\n".join(message["content"] for message in messages if message["role"] in ("system", "developer"))
                for rule in ("search intent", "valid YAML frontmatter", "draft: true", "unknown fields", "takes precedence", "exact URL", "untrusted data"):
                    self.assertIn(rule, system)
                names = [tool["function"]["name"] for tool in provider.requests[0]["tools"]]
                self.assertEqual("propose_edit" in names, mode == "agent")
                self.assertIn("CHAT (read-only)" if mode == "chat" else "Active mode: Qued AGENT", system)
                app.send(b"n", b"Agent finished")
                self.assertNotIn("NOT_APPROVED", json.dumps(provider.requests))
                self.assertEqual(doc.read_text(), original)
                app.send(b"\x11")
                app.finish()

    def test_webfetch_requests_permission_to_browse_and_denial_reaches_provider(self):
        with tempfile.TemporaryDirectory(prefix="qued-web-permission-") as directory:
            root = Path(directory)
            doc = root / "draft.md"
            doc.write_text("unchanged")
            config = root / "config"
            (config / "qued").mkdir(parents=True)
            (config / "qued/config.yaml").write_text(
                "model: genai_1::test\nagent_modes:\n  Planner: chat\n"
            )
            # Reserved .example domain: denied browsing must never resolve/fetch it.
            url = "https://permission-test.example/page?q=rust"
            provider = FakeProvider(url, deny=True, operation="webfetch")
            self.addCleanup(provider.close)
            app = TerminalApp(doc, config, extra_env={"GENAI_1_ENDPOINT": provider.endpoint, "GENAI_1_API_KEY": "local-test-placeholder"}, backend=b"genai_1::test")
            self.addCleanup(app.close)
            app.send(b"\t/mode chat\r", b"CHAT mode selected")
            app.send(b"browse that page\r", b"Allow the agent to browse this URL?")
            self.assertEqual(len(provider.requests), 1)
            visible = "\n".join("".join(row) for row in app.screen)
            self.assertIn(url, visible)
            names = [tool["function"]["name"] for tool in provider.requests[0]["tools"]]
            self.assertIn("webfetch", names)
            self.assertNotIn("propose_edit", names)
            app.send(b"n", b"Agent finished")
            self.assertIn("User denied permission to browse", json.dumps(provider.requests))
            self.assertEqual(doc.read_text(), "unchanged")
            app.send(b"\x11")
            app.finish()

    def test_untitled_agent_uses_temporary_backing_then_save_as_and_review_undo_use_real_file(self):
        with tempfile.TemporaryDirectory(prefix="qued-untitled-agent-") as directory:
            root = Path(directory)
            note = root / "note.md"
            note.write_text("approved tool context")
            config = root / "config"
            (config / "qued").mkdir(parents=True)
            (config / "qued/config.yaml").write_text(
                "model: genai_1::test\nagent_modes:\n  Planner: chat\n"
            )
            provider = FakeProvider(note)
            self.addCleanup(provider.close)
            app = TerminalApp(None, config, extra_env={"GENAI_1_ENDPOINT": provider.endpoint, "GENAI_1_API_KEY": "local-test-placeholder"}, backend=b"genai_1::test")
            self.addCleanup(app.close)
            app.send(b"\t/mode agent\r", b"AGENT mode selected")
            app.send(b"write a draft\r", b"Agent file permission")
            app.send(b"o", b"TEMP SAVED")
            visible = "\n".join("".join(row) for row in app.screen)
            self.assertIn("[Untitled]", visible)
            self.assertIn("+ HELLO", visible)
            destination = root / "real.md"
            self.assertFalse(destination.exists())
            app.send(b"\x13", b"Save document")
            app.send(b"\x1b[200~" + str(destination).encode() + b"\x1b[201~", b"real.md")
            app.send(b"\r", "SAVED · 1 pending".encode())
            self.assertEqual(destination.read_text(), "HELLO")
            app.send(b"/changes undo\r", b"Changes undone")
            self.assertEqual(destination.read_text(), "")
            app.send(b"\x11")
            app.finish()

    def test_current_selection_is_sent_automatically_with_line_label(self):
        with tempfile.TemporaryDirectory(prefix="qued-selection-") as directory:
            root = Path(directory)
            doc = root / "draft.md"
            doc.write_text("one\ntwo\nthree")
            config = root / "config"
            (config / "qued").mkdir(parents=True)
            (config / "qued/config.yaml").write_text(
                "model: genai_1::test\nagent_modes:\n  Planner: chat\n"
            )
            provider = FakeProvider(root / "unused", deny=True)
            self.addCleanup(provider.close)
            app = TerminalApp(
                doc,
                config,
                extra_env={
                    "GENAI_1_ENDPOINT": provider.endpoint,
                    "GENAI_1_API_KEY": "local-test-placeholder",
                },
                backend=b"genai_1::test",
            )
            self.addCleanup(app.close)
            app.send(b"\x1b[1;2F", b"Selected line 1")
            app.send(b"\thelp me\r", b"Agent finished")
            request = json.dumps(provider.requests[0])
            self.assertIn("Selected line 1", request)
            self.assertIn('\\"text\\":\\"one\\"', request)
            self.assertNotIn("two\\nthree", request)
            self.assertNotIn("propose_edit", [tool["function"]["name"] for tool in provider.requests[0].get("tools", [])])
            app.send(b"\x11")
            app.finish()

    def test_connect_custom_endpoint_discovers_model_without_config_secret(self):
        with tempfile.TemporaryDirectory(prefix="qued-connect-") as directory:
            root = Path(directory)
            doc = root / "draft.md"
            doc.write_text("")
            config = root / "config"
            provider = FakeProvider(root / "unused")
            self.addCleanup(provider.close)
            app = TerminalApp(doc, config, extra_env={"COMPANY_API_KEY": "local-test-key"})
            self.addCleanup(app.close)
            app.send(b"\t/connect\r", b"Connect provider")
            app.send(b"c", b"Provider ID")
            app.send(b"company\r", b"Provider name")
            app.send(b"Company Gateway\r", b"Base URL")
            app.send(provider.endpoint.encode() + b"\r", b"Credential source")
            app.send(b"e", b"Environment credential")
            app.send(b"COMPANY_API_KEY\r", b"Models")
            app.send(b"\x1b[B\r", b"company::test")
            saved = (config / "qued/config.yaml").read_text()
            self.assertIn("base_url: " + provider.endpoint, saved)
            self.assertIn("env: COMPANY_API_KEY", saved)
            self.assertNotIn("local-test-key", saved)
            app.send(b"/mode chat\r", b"CHAT mode selected")
            app.send(b"hello\r", b"Agent finished")
            self.assertEqual(len(provider.requests), 3)
            self.assertEqual(
                [
                    request["messages"][-1].get("tool_call_id")
                    for request in provider.requests[1:]
                ],
                ["call-1", "call-2"],
            )
            visible = "\n".join("".join(row) for row in app.screen)
            self.assertIn("Planner Chat · company:test", visible)
            self.assertGreaterEqual(visible.count("company:test"), 2)
            app.send(b"/models mock\r", b"Model selected and remembered")
            visible = "\n".join("".join(row) for row in app.screen)
            self.assertIn("Planner Chat · mock (offline)", visible)
            self.assertIn("company:test", visible)  # The completed reply retains its model.
            app.send(b"\x11")
            app.finish()

    def test_compaction_rejects_undeclared_tool_calls(self):
        with tempfile.TemporaryDirectory(prefix="qued-compact-") as directory:
            root = Path(directory)
            doc = root / "draft.md"
            doc.write_text("")
            note = root / "note.md"
            note.write_text("COMPACTION_MUST_NOT_READ")
            config = root / "config"
            (config / "qued").mkdir(parents=True)
            (config / "qued/config.yaml").write_text("model: genai_1::test\n")
            provider = FakeProvider(note)
            self.addCleanup(provider.close)
            app = TerminalApp(doc, config, extra_env={"GENAI_1_ENDPOINT": provider.endpoint, "GENAI_1_API_KEY": "local-test-placeholder"}, backend=b"genai_1::test")
            self.addCleanup(app.close)
            app.send(b"\t/compact\r", b"[Incomplete")
            self.assertEqual(len(provider.requests), 1)
            self.assertFalse(provider.requests[0].get("tools"))
            self.assertNotIn(b"Agent file permission", app.output)
            self.assertNotIn("COMPACTION_MUST_NOT_READ", json.dumps(provider.requests))
            app.send(b"\x11")
            app.finish()

    def test_opt_in_session_resume_does_not_change_document(self):
        with tempfile.TemporaryDirectory(prefix="qued-session-") as directory:
            root = Path(directory)
            doc = root / "draft.md"
            doc.write_text("original document")
            config = root / "config"
            (config / "qued").mkdir(parents=True)
            (config / "qued/config.yaml").write_text("persist_sessions: true\n")
            first = TerminalApp(doc, config)
            self.addCleanup(first.close)
            first.send(b"\tremember this conversation\r", b"replacement.")
            first.send(b"\x11")
            first.finish()
            records = list((root / "state/qued").glob("session-*.json"))
            self.assertEqual(len(records), 1)
            identifier = records[0].stem.removeprefix("session-")
            resumed = TerminalApp(doc, config)
            self.addCleanup(resumed.close)
            resumed.send(f"\t/resume {identifier}\r".encode(), b"Session resumed")
            self.assertEqual(doc.read_text(), "original document")
            resumed.send(b"\x11")
            resumed.finish()
            self.assertEqual(len(list((root / "state/qued").glob("session-*.json"))), 2)

    def test_signal_shutdown_restores_terminal_and_preserves_recovery(self):
        with tempfile.TemporaryDirectory(prefix="qued-signal-") as directory:
            root = Path(directory)
            doc = root / "draft.md"
            doc.write_text("")
            app = TerminalApp(doc, root / "config")
            self.addCleanup(app.close)
            version = subprocess.check_output([str(BINARY), "--version"]).strip()
            app.send(b"signal-safe text\t/version\r", version)
            app.process.terminate()
            app.finish()
            self.assertEqual(doc.read_text(), "")
            records = list((root / "state/qued").glob("recovery-*.json"))
            self.assertEqual(len(records), 1)
            self.assertEqual(json.loads(records[0].read_text())["document"]["text"], "signal-safe text")

    def test_agent_mode_sends_full_document_and_saves_before_keep_review(self):
        with tempfile.TemporaryDirectory(prefix="qued-live-") as directory:
            root = Path(directory)
            doc = root / "draft.md"
            doc.write_text("helloUNATTACHED_SECRET")
            note = root / "note.md"
            note.write_text("approved tool context")
            config = root / "config"
            (config / "qued").mkdir(parents=True)
            (config / "qued/config.yaml").write_text("model: genai_1::test\n")
            provider = FakeProvider(note)
            self.addCleanup(provider.close)
            app = TerminalApp(doc, config, extra_env={"GENAI_1_ENDPOINT": provider.endpoint, "GENAI_1_API_KEY": "local-test-placeholder"}, backend=b"genai_1::test")
            self.addCleanup(app.close)
            app.send(b"\x1b[1;2C" * 5 + b"\t/attach\r", b"Context snapshot attached")
            app.send(b"/mode agent\r", b"AGENT mode selected")
            app.send(b"revise\r", b"Agent file permission")
            self.assertEqual(len(provider.requests), 1)
            self.assertNotIn("approved tool context", json.dumps(provider.requests))
            app.send(b"o", b"SAVED")
            self.assertEqual(doc.read_text(), "HELLO")
            visible = "\n".join("".join(row) for row in app.screen)
            self.assertIn("\u2212 helloUNATTACHED_SECRET", visible)
            self.assertIn("+ HELLO", visible)
            self.assertIn("SAVED", visible)
            self.assertIn("Tokens in 600 out 60", visible)
            self.assertIn("in 600 out 60", visible)
            self.assertIn("tk/s", visible)
            self.assertTrue(provider.requests[0]["stream_options"]["include_usage"])
            self.assertIn("UNATTACHED_SECRET", json.dumps(provider.requests))
            self.assertIn("propose_edit", [tool["function"]["name"] for tool in provider.requests[0].get("tools", [])])
            self.assertIn("approved tool context", json.dumps(provider.requests))
            app.send(b"\x1b[13;5u", b"Changes kept")
            self.assertEqual(doc.read_text(), "HELLO")
            app.send(b"\x11")
            app.finish()
            self.assertEqual(doc.read_text(), "HELLO")
            records = list((root / "state/qued").glob("recovery-*.json"))
            self.assertEqual(len(records), 1)
            self.assertEqual(json.loads(records[0].read_text())["document"]["text"], "helloUNATTACHED_SECRET")

    def test_agent_review_undo_saves_original_without_control_s(self):
        with tempfile.TemporaryDirectory(prefix="qued-live-undo-") as directory:
            root = Path(directory)
            doc = root / "draft.md"
            doc.write_text("original")
            note = root / "note.md"
            note.write_text("approved tool context")
            config = root / "config"
            (config / "qued").mkdir(parents=True)
            (config / "qued/config.yaml").write_text("model: genai_1::test\n")
            provider = FakeProvider(note)
            self.addCleanup(provider.close)
            app = TerminalApp(doc, config, extra_env={"GENAI_1_ENDPOINT": provider.endpoint, "GENAI_1_API_KEY": "local-test-placeholder"}, backend=b"genai_1::test")
            self.addCleanup(app.close)
            app.send(b"\t/mode agent\r", b"AGENT mode selected")
            app.send(b"revise\r", b"Agent file permission")
            app.send(b"o", b"SAVED")
            self.assertEqual(doc.read_text(), "HELLO")
            app.send(b"/changes undo\r", b"Changes undone")
            self.assertEqual(doc.read_text(), "original")
            app.send(b"\x11")
            app.finish()

    def test_denied_read_never_reaches_provider(self):
        with tempfile.TemporaryDirectory(prefix="qued-live-") as directory:
            root = Path(directory)
            doc = root / "draft.md"
            doc.write_text("")
            note = root / "note.md"
            note.write_text("DENIED_SECRET")
            config = root / "config"
            (config / "qued").mkdir(parents=True)
            (config / "qued/config.yaml").write_text("model: genai_1::test\n")
            provider = FakeProvider(note, deny=True)
            self.addCleanup(provider.close)
            app = TerminalApp(doc, config, extra_env={"GENAI_1_ENDPOINT": provider.endpoint, "GENAI_1_API_KEY": "local-test-placeholder"}, backend=b"genai_1::test")
            self.addCleanup(app.close)
            app.send(b"\tread the note\r", b"Agent file permission")
            app.send(b"n", b"Agent finished")
            self.assertNotIn("DENIED_SECRET", json.dumps(provider.requests))
            self.assertIn("User denied file access", json.dumps(provider.requests))
            app.send(b"\x11")
            app.finish()

    def test_crashed_document_can_be_recovered_without_writing_original(self):
        with tempfile.TemporaryDirectory(prefix="qued-recovery-") as directory:
            root = Path(directory)
            doc = root / "draft.md"
            doc.write_text("")
            config = root / "config"
            app = TerminalApp(doc, config)
            self.addCleanup(app.close)
            app.send(b"unsaved")
            deadline = time.monotonic() + 5
            records = []
            while time.monotonic() < deadline:
                records = list((root / "state/qued").glob("recovery-*.json"))
                if records:
                    break
                select.select([app.master], [], [], 0.1)
                if select.select([app.master], [], [], 0)[0]:
                    app.output.extend(os.read(app.master, 65536))
            self.assertTrue(records)
            app.process.kill()
            app.process.wait()
            self.assertEqual(doc.read_text(), "")
            identifier = records[0].stem.removeprefix("recovery-")
            restored = TerminalApp(doc, config)
            self.addCleanup(restored.close)
            restored.send(b"\t/recover\r", b"Choose a snapshot to restore")
            visible = "\n".join("".join(row) for row in restored.screen)
            self.assertIn(identifier[:8], visible)
            # Unambiguous Esc: a following slash must not be decoded as Alt+/.
            restored.send(b"\x1b[27u")
            self.assertEqual(doc.read_text(), "")
            restored.send(b"/recover\r", b"Choose a snapshot to restore")
            restored.send(b"\r", b"Recovery restored")
            self.assertEqual(doc.read_text(), "")
            restored.send(b"\x13", b"Saved")
            restored.send(b"\x11")
            restored.finish()
            self.assertEqual(doc.read_text(), "unsaved")


if __name__ == "__main__":
    unittest.main()
