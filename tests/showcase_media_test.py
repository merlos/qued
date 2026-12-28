#!/usr/bin/env python3
"""Offline regression checks for the showcase media pipeline."""

import importlib.util
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch


ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location(
    "showcase", ROOT / "scripts" / "create_showcase_videos.py"
)
showcase = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(showcase)


class ShowcaseMediaTests(unittest.TestCase):
    def test_end_cards_use_public_site_and_live_workflow(self):
        timeline = {
            "duration": 125,
            "Markdown editing": 4,
            "Git status": 14,
            "Git diff": 19,
            "File explorer": 34,
            "Live Agent prompt": 39,
            "Live Agent completed": 87,
            "Inline Agent diff": 93,
            "Keep Agent edit": 101,
            "Agent roles": 106,
            "Collapsible workspace": 113,
        }
        for graph in (
            showcase.showcase_filter(timeline),
            showcase.teaser_filter(timeline),
        ):
            self.assertIn("qued.merlos.org", graph)
            self.assertNotIn("github.com/merlos/qued", graph)
            self.assertNotIn("OFFLINE MOCK", graph)
        self.assertIn("REVIEW EVERY CHANGE", showcase.teaser_filter(timeline))

    def test_generated_media_syncs_only_public_assets(self):
        timeline = {
            "Markdown editing": 4,
            "Git diff": 19,
            "Inline Agent diff": 93,
        }
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            output = root / "artifacts"
            output.mkdir()
            master = root / "capture.mp4"
            teaser = output / "qued-teaser-30s.mp4"
            showcase_video = output / "qued-showcase-90s.mp4"
            teaser.write_bytes(b"teaser")
            showcase_video.write_bytes(b"showcase")
            (output / "credentials.yaml").write_text("not public")

            def fake_run(command):
                Path(command[-1]).write_bytes(b"media")

            with patch.object(showcase, "ROOT", root), patch.object(
                showcase, "run", side_effect=fake_run
            ) as commands:
                showcase.generate_media(
                    master,
                    timeline,
                    teaser,
                    showcase_video,
                    output,
                    sync_website=True,
                )
            self.assertEqual(commands.call_count, 5)
            media = root / "website" / "public" / "media"
            self.assertEqual(len(list(media.iterdir())), 7)
            self.assertFalse((media / "credentials.yaml").exists())
            self.assertTrue((media / "qued-agent-workflow.gif").exists())
            self.assertTrue((media / "qued-agent-workflow.webp").exists())


if __name__ == "__main__":
    unittest.main()
