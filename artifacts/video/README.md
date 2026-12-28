# Qued showcase videos

Generate both videos from a fresh real-UI recording:

```sh
python3 scripts/create_showcase_videos.py
```

This temporarily opens a fullscreen Foot terminal on an unused Hyprland
workspace and uses Omarchy's screen recorder. It creates an isolated demo Git
repository and Qued configuration under `/tmp/opencode`; normal Qued state and
project files are not modified. The configured Qued directory—including any
credential file—is copied into that private temporary directory and deleted
when the script exits.

## Selecting the live model

The live Agent scene defaults to:

```text
AgentHub::ollama/gemma4:e4b
```

Change it without editing the script:

```sh
python3 scripts/create_showcase_videos.py --model 'ollama::gemma3:4b'
```

The model must already be usable through your Qued configuration. Run
`/connect` in Qued first when adding a provider. The default is also easy to
change near the top of the script as `DEFAULT_MODEL`.

To render again without controlling the desktop, reuse a master capture:

```sh
python3 scripts/create_showcase_videos.py \
  --master ~/Videos/screenrecording-....mp4 \
  --timeline artifacts/video/qued-showcase-timeline.json
```

Requirements:

- Recording: Omarchy/Hyprland, Foot, `wtype`, Git, Cargo, and FFmpeg
- Re-rendering: Python 3, FFmpeg, and the Noto Sans fonts

The soundtrack is generated locally by the script. No TTS or downloaded music
is used. The AI segment is a real Agent request: the video shows the typed
prompt, streamed response, inline diff, and Keep action. The script waits for
the document save rather than assuming a fixed model response time.

The same run also generates:

- Three 1920×1080 PNG screenshots
- `qued-agent-workflow.webp`, a 15-second animated WebP
- `qued-agent-workflow.gif`, a broadly compatible fallback
- `qued-showcase-timeline.json` for re-rendering

By default these media files and both MP4s are copied to
`website/public/media`. Pass `--no-website-sync` to keep outputs only in this
directory. Website development and builds also copy them automatically; only
the canonical assets here need to be committed.

Run the offline media pipeline regression checks with:

```sh
python3 tests/showcase_media_test.py
```
