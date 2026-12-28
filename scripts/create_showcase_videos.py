#!/usr/bin/env python3
"""Record and render Qued's 30-second and 90-second showcase videos.

Recording requires an Omarchy/Hyprland desktop. Rendering an existing master
capture only requires Python and FFmpeg:

    python3 scripts/create_showcase_videos.py
    python3 scripts/create_showcase_videos.py --master path/to/capture.mp4
"""

from __future__ import annotations

import argparse
import array
import json
import math
import os
import shutil
import subprocess
import tempfile
import time
import wave
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
DEFAULT_OUTPUT = ROOT / "artifacts" / "video"
DEFAULT_MODEL = "AgentHub::ollama/gemma4:e4b"
PUBLIC_URL = "qued.merlos.org"
FONT_REGULAR = "/usr/share/fonts/noto/NotoSans-Regular.ttf"
FONT_BOLD = "/usr/share/fonts/noto/NotoSans-Bold.ttf"


def run(
    command: list[str],
    *,
    cwd: Path | None = None,
    capture: bool = False,
    check: bool = True,
) -> subprocess.CompletedProcess[str]:
    display = [
        "<filter graph>" if len(argument) > 240 else argument for argument in command
    ]
    print("+", " ".join(display))
    return subprocess.run(
        command,
        cwd=cwd,
        check=check,
        text=True,
        capture_output=capture,
    )


def require(commands: list[str]) -> None:
    missing = [command for command in commands if shutil.which(command) is None]
    if missing:
        raise SystemExit(f"Missing required commands: {', '.join(missing)}")


def write_demo(demo: Path) -> None:
    (demo / "docs").mkdir(parents=True)
    (demo / "src").mkdir()
    (demo / "config").mkdir()
    (demo / "README.md").write_text(
        """# Qued Launch Notes

A fast terminal workspace for writing, reviewing, and shipping Markdown.

## Today

- Polish the release announcement
- Review the Rust example
- Stage the documentation update

## Example

```rust
fn main() {
    println!("Write. Review. Ship.");
}
```

> Keep your hands on the keyboard and your work in context.
"""
    )
    (demo / "docs" / "roadmap.md").write_text(
        """# Roadmap

- [x] UTF-8 editor
- [x] Integrated assistant
- [x] Inline Keep / Undo review
- [ ] Publish the next release
"""
    )
    (demo / "src" / "example.rs").write_text(
        """fn greeting(name: &str) -> String {
    format!("Welcome to Qued, {name}!")
}

fn main() {
    println!("{}", greeting("writer"));
}
"""
    )
    (demo / "config" / "theme.yaml").write_text("theme: mocha\nprofile: vscode\n")
    run(["git", "init", "-q"], cwd=demo)
    run(["git", "config", "user.name", "Qued Demo"], cwd=demo)
    run(["git", "config", "user.email", "demo@qued.local"], cwd=demo)
    run(["git", "add", "."], cwd=demo)
    run(["git", "commit", "-qm", "Create Qued showcase"], cwd=demo)
    with (demo / "docs" / "roadmap.md").open("a") as file:
        file.write(
            "\n## Release\n\n"
            "The terminal editor for focused writing and safe AI-assisted revision.\n"
        )
    run(["git", "add", "docs/roadmap.md"], cwd=demo)
    example = demo / "src" / "example.rs"
    example.write_text(
        example.read_text().replace("Welcome to Qued", "Write confidently with Qued")
    )


def hypr_json(command: str) -> object:
    result = run(["hyprctl", command, "-j"], capture=True)
    return json.loads(result.stdout)


def hypr_dispatch(expression: str, *, check: bool = True) -> None:
    run(["hyprctl", "dispatch", expression], check=check)


def find_client(app_id: str, timeout: float = 10.0) -> dict[str, object]:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        clients = hypr_json("clients")
        assert isinstance(clients, list)
        for client in clients:
            if client.get("class") == app_id:
                return client
        time.sleep(0.2)
    raise RuntimeError(f"Foot window {app_id!r} did not appear")


def key(name: str, *modifiers: str) -> None:
    command = ["wtype"]
    for modifier in modifiers:
        command += ["-M", modifier]
    command += ["-k", name]
    for modifier in reversed(modifiers):
        command += ["-m", modifier]
    run(command)


def type_text(text: str, delay_ms: int = 42) -> None:
    run(["wtype", "-d", str(delay_ms), text])


def default_qued_config_dir() -> Path:
    root = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config"))
    return root / "qued"


def video_duration(path: Path) -> float:
    result = run(
        [
            "ffprobe",
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
            str(path),
        ],
        capture=True,
    )
    return float(result.stdout.strip())


def record_master(
    work: Path,
    *,
    no_build: bool,
    model: str,
    config_dir: Path,
    agent_timeout: float,
) -> tuple[Path, dict[str, float]]:
    require(["cargo", "foot", "git", "hyprctl", "omarchy", "wtype"])
    if not no_build:
        run(["cargo", "build"], cwd=ROOT)
    binary = ROOT / "target" / "debug" / "qued"
    if not binary.exists():
        raise SystemExit(f"Qued binary not found: {binary}; run cargo build")

    if not (config_dir / "config.yaml").exists():
        raise SystemExit(
            f"Qued configuration not found at {config_dir}; configure the live "
            "provider with /connect first"
        )

    demo = work / "demo"
    xdg = work / "xdg"
    for directory in (xdg / "config", xdg / "data", xdg / "state"):
        directory.mkdir(parents=True)
    # Keep normal Qued state untouched. The private temporary copy may include
    # credentials.yaml, but is deleted when this script exits.
    shutil.copytree(config_dir, xdg / "config" / "qued", dirs_exist_ok=True)
    write_demo(demo)

    launch = work / "launch.sh"
    launch.write_text(
        "#!/usr/bin/env bash\n"
        f"cd {shlex_quote(str(demo))}\n"
        f"export XDG_CONFIG_HOME={shlex_quote(str(xdg / 'config'))}\n"
        f"export XDG_DATA_HOME={shlex_quote(str(xdg / 'data'))}\n"
        f"export XDG_STATE_HOME={shlex_quote(str(xdg / 'state'))}\n"
        "unset NO_COLOR\n"
        "export COLORTERM=truecolor\n"
        f"exec {shlex_quote(str(binary))} README.md\n"
    )
    launch.chmod(0o755)

    active = hypr_json("activeworkspace")
    assert isinstance(active, dict)
    original_workspace = str(active["name"])
    workspaces = hypr_json("workspaces")
    assert isinstance(workspaces, list)
    used_ids = {
        int(workspace["id"])
        for workspace in workspaces
        if isinstance(workspace.get("id"), int) and int(workspace["id"]) > 0
    }
    workspace = next(number for number in range(9, 100) if number not in used_ids)
    app_id = f"qued-showcase-{os.getpid()}"
    process: subprocess.Popen[bytes] | None = None
    address = ""
    recording = False
    timeline: dict[str, float] = {}

    try:
        process = subprocess.Popen(
            [
                "foot",
                "-a",
                app_id,
                "-T",
                "Qued Showcase",
                "--font=JetBrainsMono Nerd Font:size=16",
                str(launch),
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        client = find_client(app_id)
        address = str(client["address"])
        hypr_dispatch(
            f'hl.dsp.window.move({{ workspace = "{workspace}", '
            f'window = "address:{address}" }})'
        )
        hypr_dispatch(f'hl.dsp.focus({{ workspace = "{workspace}" }})')
        hypr_dispatch(f'hl.dsp.focus({{ window = "address:{address}" }})')
        hypr_dispatch(
            'hl.dsp.window.fullscreen({ mode = "fullscreen", action = "set", '
            f'window = "address:{address}" }})'
        )
        time.sleep(3)
        # Chat is focused on pristine startup. Select the requested model before
        # recording so setup UI and credentials never appear in the video.
        type_text(f"/models {model}", 15)
        key("Return")
        time.sleep(4)
        run(["omarchy", "screenrecord", "--fullscreen"])
        recording = True
        started = time.monotonic()

        def scene(label: str) -> None:
            elapsed = time.monotonic() - started
            timeline[label] = elapsed
            print(f"[{elapsed:05.1f}s] {label}")

        time.sleep(4)
        scene("Markdown editing")
        key("Tab")
        time.sleep(1)
        key("End", "ctrl")
        key("Return")
        key("Return")
        type_text("## Ready to ship")
        key("Return")
        type_text("Qued keeps every revision focused, visible, and safe.", 32)
        time.sleep(2)
        key("s", "ctrl")
        time.sleep(4)

        scene("Git status")
        key("g", "ctrl", "shift")
        time.sleep(5)
        scene("Git diff")
        key("Down")
        time.sleep(1)
        key("Return")
        time.sleep(6)
        type_text("v", 80)
        time.sleep(5)
        key("w", "ctrl")
        time.sleep(3)

        scene("File explorer")
        key("e", "ctrl", "shift")
        time.sleep(5)

        scene("Live Agent prompt")
        key("Tab")  # Files -> Chat
        time.sleep(1)
        before_agent = (demo / "README.md").read_bytes()
        prompt = (
            "Rewrite the opening sentence in a confident voice and add a Benefits "
            "section with three concise bullets. Keep the code example unchanged."
        )
        type_text(prompt, 24)
        time.sleep(2)
        key("Return")
        scene("Live Agent response")
        deadline = time.monotonic() + agent_timeout
        while (demo / "README.md").read_bytes() == before_agent:
            if time.monotonic() >= deadline:
                key("Escape")
                raise RuntimeError(
                    f"Live Agent did not save an edit within {agent_timeout:.0f}s. "
                    f"Verify that {model!r} supports Qued's edit tools."
                )
            time.sleep(0.25)
        scene("Live Agent completed")
        time.sleep(6)
        key("Tab")  # Chat -> Editor, keeping the response visible beside the diff
        scene("Inline Agent diff")
        time.sleep(8)
        key("Return", "ctrl")
        scene("Keep Agent edit")
        time.sleep(5)

        scene("Agent roles")
        for _ in range(3):
            key("Tab", "shift")
            time.sleep(2)
        time.sleep(1)

        scene("Collapsible workspace")
        key("b", "ctrl", "shift")
        time.sleep(5)
        key("b", "ctrl", "shift")
        time.sleep(7)

        stopped = run(
            ["omarchy", "screenrecord", "--stop-recording"], capture=True
        )
        recording = False
        candidates = [
            Path(line.strip())
            for line in stopped.stdout.splitlines()
            if line.strip().endswith(".mp4")
        ]
        master = next((path for path in reversed(candidates) if path.exists()), None)
        if master is None:
            raise RuntimeError(
                "Screen recorder did not return a usable MP4 path:\n" + stopped.stdout
            )
        timeline["duration"] = video_duration(master)
        return master, timeline
    finally:
        if recording:
            run(
                ["omarchy", "screenrecord", "--stop-recording"],
                capture=True,
                check=False,
            )
        if address:
            hypr_dispatch(
                f'hl.dsp.window.close({{ window = "address:{address}" }})',
                check=False,
            )
        if process is not None and process.poll() is None:
            process.terminate()
        hypr_dispatch(
            f'hl.dsp.focus({{ workspace = "{original_workspace}" }})', check=False
        )


def shlex_quote(value: str) -> str:
    import shlex

    return shlex.quote(value)


def generate_music(path: Path, duration: float = 95.0, sample_rate: int = 32_000) -> None:
    """Generate an original instrumental synth bed without external libraries."""
    chords = (
        (110.00, 130.81, 164.81),
        (87.31, 110.00, 130.81),
        (98.00, 123.47, 146.83),
        (82.41, 103.83, 130.81),
    )
    notes = (220.00, 261.63, 293.66, 329.63, 392.00, 329.63, 293.66, 261.63)
    total = int(duration * sample_rate)
    chunk_size = 4096
    with wave.open(str(path), "wb") as output:
        output.setnchannels(1)
        output.setsampwidth(2)
        output.setframerate(sample_rate)
        for first in range(0, total, chunk_size):
            samples = array.array("h")
            for index in range(first, min(total, first + chunk_size)):
                t = index / sample_rate
                chord = chords[int(t / 4) % len(chords)]
                pad = sum(
                    math.sin(2 * math.pi * frequency * t)
                    + 0.28 * math.sin(4 * math.pi * frequency * t)
                    for frequency in chord
                )
                pulse_time = t % 0.5
                note = notes[int(t / 0.5) % len(notes)]
                pulse = (
                    math.exp(-9 * pulse_time)
                    * (
                        math.sin(2 * math.pi * note * pulse_time)
                        + 0.22 * math.sin(4 * math.pi * note * pulse_time)
                    )
                    if pulse_time < 0.34
                    else 0.0
                )
                beat_time = t % 1.0
                kick = (
                    math.exp(-15 * beat_time)
                    * math.sin(
                        2
                        * math.pi
                        * (
                            70 * beat_time
                            + 55 * (1 - math.exp(-18 * beat_time)) / 18
                        )
                    )
                    if beat_time < 0.28
                    else 0.0
                )
                hat_time = (t - 0.25) % 0.5
                hat = (
                    math.exp(-42 * hat_time)
                    * (
                        math.sin(2 * math.pi * 6_127 * t)
                        + math.sin(2 * math.pi * 8_531 * t)
                    )
                    if hat_time < 0.06
                    else 0.0
                )
                fade = min(1.0, t / 2, max(0.0, (duration - t) / 3))
                value = fade * (0.045 * pad + 0.10 * pulse + 0.17 * kick + 0.009 * hat)
                samples.append(max(-32767, min(32767, int(value * 24_000))))
            output.writeframes(samples.tobytes())


def showcase_filter(timeline: dict[str, float]) -> str:
    duration = timeline["duration"]
    speed = 72.0 / duration

    def output_time(scene: str) -> float:
        return 3.0 + timeline[scene] * speed

    editing = output_time("Markdown editing")
    git_status = output_time("Git status")
    git_diff = output_time("Git diff")
    files = output_time("File explorer")
    prompt = output_time("Live Agent prompt")
    completed = output_time("Live Agent completed")
    inline_diff = output_time("Inline Agent diff")
    kept = output_time("Keep Agent edit")
    agents = output_time("Agent roles")
    collapse = output_time("Collapsible workspace")
    return f"""
color=c=0x11111b:s=1920x1080:d=3:r=30,drawbox=x=140:y=250:w=18:h=420:color=0xcba6f7:t=fill,drawtext=fontfile={FONT_BOLD}:text='QUED':fontcolor=0xcba6f7:fontsize=122:x=205:y=285,drawtext=fontfile={FONT_REGULAR}:text='Write. Review. Ship.':fontcolor=white:fontsize=54:x=215:y=465,drawtext=fontfile={FONT_REGULAR}:text='A terminal editor for focused work':fontcolor=0xa6adc8:fontsize=30:x=218:y=550[title];
[0:v]trim=start=0:end={duration:.3f},setpts={speed:.8f}*PTS,scale=1920:1080:flags=lanczos,fps=30[master];
color=c=0x181825:s=1920x1080:d=10:r=30,drawtext=fontfile={FONT_BOLD}:text='BUILT FOR FLOW':fontcolor=0xcba6f7:fontsize=76:x=(w-text_w)/2:y=270,drawtext=fontfile={FONT_REGULAR}:text='UTF-8 editing  •  Project files  •  Git  •  Safe edit review':fontcolor=white:fontsize=38:x=(w-text_w)/2:y=440,drawtext=fontfile={FONT_REGULAR}:text='Keyboard-first. Mouse-friendly. Your work stays visible.':fontcolor=0xa6adc8:fontsize=30:x=(w-text_w)/2:y=535[features];
color=c=0x11111b:s=1920x1080:d=5:r=30,drawtext=fontfile={FONT_BOLD}:text='QUED':fontcolor=0xcba6f7:fontsize=104:x=(w-text_w)/2:y=270,drawtext=fontfile={FONT_REGULAR}:text='Terminal editing, thoughtfully assisted.':fontcolor=white:fontsize=42:x=(w-text_w)/2:y=445,drawtext=fontfile={FONT_REGULAR}:text='{PUBLIC_URL}':fontcolor=0x89b4fa:fontsize=30:x=(w-text_w)/2:y=550[outro];
[title][master][features][outro]concat=n=4:v=1:a=0[base];
[base]drawbox=x=38:y=h-164:w=920:h=104:color=0x11111bdd:t=fill:enable='between(t,3,75)',drawtext=fontfile={FONT_BOLD}:text='FAST MARKDOWN EDITING':fontcolor=0xcba6f7:fontsize=38:x=70:y=h-135:enable='between(t,{editing:.3f},{git_status:.3f})',drawtext=fontfile={FONT_BOLD}:text='GIT STATUS — BUILT IN':fontcolor=0xa6e3a1:fontsize=38:x=70:y=h-135:enable='between(t,{git_status:.3f},{git_diff:.3f})',drawtext=fontfile={FONT_BOLD}:text='FULL-FILE DIFFS • WORD HIGHLIGHTS':fontcolor=0xa6e3a1:fontsize=34:x=70:y=h-132:enable='between(t,{git_diff:.3f},{files:.3f})',drawtext=fontfile={FONT_BOLD}:text='PROJECT FILES — ALWAYS IN REACH':fontcolor=0x89b4fa:fontsize=34:x=70:y=h-132:enable='between(t,{files:.3f},{prompt:.3f})',drawtext=fontfile={FONT_BOLD}:text='YOUR PROMPT → LIVE AGENT RESPONSE':fontcolor=0xf9e2af:fontsize=34:x=70:y=h-132:enable='between(t,{prompt:.3f},{completed:.3f})',drawtext=fontfile={FONT_BOLD}:text='INLINE DIFF • KEEP OR UNDO':fontcolor=0xa6e3a1:fontsize=36:x=70:y=h-134:enable='between(t,{completed:.3f},{kept:.3f})',drawtext=fontfile={FONT_BOLD}:text='CHAT OR AGENT • BUILT-IN ROLES':fontcolor=0xcba6f7:fontsize=34:x=70:y=h-132:enable='between(t,{kept:.3f},{collapse:.3f})',drawtext=fontfile={FONT_BOLD}:text='COLLAPSIBLE, RESPONSIVE WORKSPACE':fontcolor=0x89b4fa:fontsize=34:x=70:y=h-132:enable='between(t,{collapse:.3f},75)'[vout];
[1:a]atrim=duration=90,asetpts=PTS-STARTPTS,volume=0.75,afade=t=out:st=87:d=3[aout]
""".strip()


def teaser_filter(timeline: dict[str, float]) -> str:
    editing = timeline["Markdown editing"]
    git_diff = timeline["Git diff"]
    prompt = timeline["Live Agent prompt"]
    completed = timeline["Live Agent completed"]
    inline_diff = timeline["Inline Agent diff"]
    response_start = max(prompt, completed - 5)
    response_padding = max(0.0, 5 - (completed - response_start))
    return f"""
color=c=0x11111b:s=1920x1080:d=2:r=30,drawtext=fontfile={FONT_BOLD}:text='QUED':fontcolor=0xcba6f7:fontsize=126:x=(w-text_w)/2:y=315,drawtext=fontfile={FONT_REGULAR}:text='Write. Review. Ship.':fontcolor=white:fontsize=46:x=(w-text_w)/2:y=490[title];
[0:v]trim=start={editing:.3f}:end={editing + 4:.3f},setpts=PTS-STARTPTS,scale=1920:1080:flags=lanczos,fps=30[s1];
[0:v]trim=start={git_diff:.3f}:end={git_diff + 4:.3f},setpts=PTS-STARTPTS,scale=1920:1080:flags=lanczos,fps=30[s2];
[0:v]trim=start={prompt:.3f}:end={prompt + 5:.3f},setpts=PTS-STARTPTS,scale=1920:1080:flags=lanczos,fps=30[s3];
[0:v]trim=start={response_start:.3f}:end={completed:.3f},setpts=PTS-STARTPTS,scale=1920:1080:flags=lanczos,fps=30,tpad=stop_mode=clone:stop_duration={response_padding:.3f}[s4];
[0:v]trim=start={inline_diff:.3f}:end={inline_diff + 5:.3f},setpts=PTS-STARTPTS,scale=1920:1080:flags=lanczos,fps=30[s5];
color=c=0x181825:s=1920x1080:d=5:r=30,drawtext=fontfile={FONT_BOLD}:text='QUED':fontcolor=0xcba6f7:fontsize=92:x=(w-text_w)/2:y=315,drawtext=fontfile={FONT_REGULAR}:text='Terminal editing, thoughtfully assisted.':fontcolor=white:fontsize=38:x=(w-text_w)/2:y=465,drawtext=fontfile={FONT_REGULAR}:text='{PUBLIC_URL}':fontcolor=0x89b4fa:fontsize=27:x=(w-text_w)/2:y=545[outro];
[title][s1][s2][s3][s4][s5][outro]concat=n=7:v=1:a=0[base];
[base]drawbox=x=40:y=h-170:w=900:h=110:color=0x11111be6:t=fill:enable='between(t,2,25)',drawtext=fontfile={FONT_BOLD}:text='EDIT AT SPEED':fontcolor=0xcba6f7:fontsize=42:x=70:y=h-140:enable='between(t,2,6)',drawtext=fontfile={FONT_BOLD}:text='GIT — IN CONTEXT':fontcolor=0xa6e3a1:fontsize=42:x=70:y=h-140:enable='between(t,6,10)',drawtext=fontfile={FONT_BOLD}:text='PROMPT THE AGENT':fontcolor=0xf9e2af:fontsize=42:x=70:y=h-140:enable='between(t,10,15)',drawtext=fontfile={FONT_BOLD}:text='WATCH THE LIVE RESPONSE':fontcolor=0xcba6f7:fontsize=38:x=70:y=h-138:enable='between(t,15,20)',drawtext=fontfile={FONT_BOLD}:text='REVIEW EVERY CHANGE':fontcolor=0xa6e3a1:fontsize=40:x=70:y=h-140:enable='between(t,20,25)'[vout];
[1:a]atrim=duration=30,asetpts=PTS-STARTPTS,volume=0.8,afade=t=out:st=27:d=3[aout]
""".strip()


def render(master: Path, music: Path, output: Path, graph: str, duration: int) -> None:
    run(
        [
            "ffmpeg",
            "-y",
            "-hide_banner",
            "-loglevel",
            "warning",
            "-i",
            str(master),
            "-i",
            str(music),
            "-filter_complex",
            graph,
            "-map",
            "[vout]",
            "-map",
            "[aout]",
            "-c:v",
            "libx264",
            "-preset",
            "medium",
            "-crf",
            "18",
            "-pix_fmt",
            "yuv420p",
            "-r",
            "30",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-movflags",
            "+faststart",
            "-t",
            str(duration),
            str(output),
        ]
    )


def generate_media(
    master: Path,
    timeline: dict[str, float],
    teaser: Path,
    showcase: Path,
    output_dir: Path,
    *,
    sync_website: bool,
) -> None:
    screenshots = {
        "qued-editor.png": timeline["Markdown editing"] + 3,
        "qued-git-diff.png": timeline["Git diff"] + 4,
        "qued-agent-review.png": timeline["Inline Agent diff"] + 2,
    }
    for name, timestamp in screenshots.items():
        run(
            [
                "ffmpeg",
                "-y",
                "-hide_banner",
                "-loglevel",
                "warning",
                "-ss",
                f"{timestamp:.3f}",
                "-i",
                str(master),
                "-frames:v",
                "1",
                "-update",
                "1",
                "-vf",
                "scale=1920:1080:flags=lanczos",
                str(output_dir / name),
            ]
        )

    animated_webp = output_dir / "qued-agent-workflow.webp"
    run(
        [
            "ffmpeg",
            "-y",
            "-hide_banner",
            "-loglevel",
            "warning",
            "-ss",
            "10",
            "-t",
            "15",
            "-i",
            str(teaser),
            "-an",
            "-vf",
            "fps=10,scale=960:-2:flags=lanczos",
            "-c:v",
            "libwebp",
            "-lossless",
            "0",
            "-compression_level",
            "6",
            "-q:v",
            "65",
            "-loop",
            "0",
            str(animated_webp),
        ]
    )
    animated_gif = output_dir / "qued-agent-workflow.gif"
    run(
        [
            "ffmpeg",
            "-y",
            "-hide_banner",
            "-loglevel",
            "warning",
            "-ss",
            "10",
            "-t",
            "15",
            "-i",
            str(teaser),
            "-filter_complex",
            (
                "[0:v]fps=8,scale=800:-2:flags=lanczos,split[a][b];"
                "[a]palettegen=max_colors=128[p];"
                "[b][p]paletteuse=dither=bayer:bayer_scale=5"
            ),
            "-loop",
            "0",
            str(animated_gif),
        ]
    )

    if sync_website:
        website_media = ROOT / "website" / "public" / "media"
        website_media.mkdir(parents=True, exist_ok=True)
        for source in (
            teaser,
            showcase,
            animated_webp,
            animated_gif,
            *(output_dir / name for name in screenshots),
        ):
            shutil.copy2(source, website_media / source.name)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--master",
        type=Path,
        help="Render from an existing master capture instead of recording",
    )
    parser.add_argument(
        "--timeline",
        type=Path,
        help="Timeline JSON produced with the master capture (required with --master)",
    )
    parser.add_argument(
        "--model",
        default=DEFAULT_MODEL,
        help=f"Qued provider::model used for the live Agent scene (default: {DEFAULT_MODEL})",
    )
    parser.add_argument(
        "--qued-config-dir",
        type=Path,
        default=default_qued_config_dir(),
        help="Configured Qued directory copied privately for the recording",
    )
    parser.add_argument(
        "--agent-timeout",
        type=float,
        default=90,
        help="Seconds to wait for the live Agent to save its edit (default: 90)",
    )
    parser.add_argument(
        "--output-dir",
        type=Path,
        default=DEFAULT_OUTPUT,
        help=f"Output directory (default: {DEFAULT_OUTPUT})",
    )
    parser.add_argument(
        "--no-build",
        action="store_true",
        help="Use target/debug/qued without running cargo build",
    )
    parser.add_argument(
        "--no-website-sync",
        action="store_true",
        help="Do not copy rendered videos and images into website/public/media",
    )
    args = parser.parse_args()

    require(["ffmpeg", "ffprobe"])
    for font in (FONT_REGULAR, FONT_BOLD):
        if not Path(font).exists():
            raise SystemExit(f"Required title font not found: {font}")
    args.output_dir.mkdir(parents=True, exist_ok=True)

    temp_root = Path("/tmp/opencode")
    temp_root.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qued-showcase-", dir=temp_root) as temporary:
        work = Path(temporary)
        if args.master:
            if args.timeline is None:
                raise SystemExit("--timeline is required when using --master")
            master = args.master.resolve()
            timeline = json.loads(args.timeline.read_text())
            selected_model = str(timeline.get("model", args.model))
            timeline["duration"] = video_duration(master)
        else:
            master, timeline = record_master(
                work,
                no_build=args.no_build,
                model=args.model,
                config_dir=args.qued_config_dir.expanduser().resolve(),
                agent_timeout=args.agent_timeout,
            )
            selected_model = args.model
        if not master.exists():
            raise SystemExit(f"Master capture not found: {master}")
        timeline_path = args.output_dir / "qued-showcase-timeline.json"
        timeline_path.write_text(
            json.dumps(
                {"model": selected_model, **timeline},
                indent=2,
                sort_keys=True,
            )
            + "\n"
        )
        music = work / "music.wav"
        print("Generating original instrumental soundtrack...")
        generate_music(music)
        teaser = args.output_dir / "qued-teaser-30s.mp4"
        showcase = args.output_dir / "qued-showcase-90s.mp4"
        render(master, music, teaser, teaser_filter(timeline), 30)
        render(master, music, showcase, showcase_filter(timeline), 90)
        generate_media(
            master,
            timeline,
            teaser,
            showcase,
            args.output_dir,
            sync_website=not args.no_website_sync,
        )
        print(f"\nCreated:\n  {teaser}\n  {showcase}\n  {timeline_path}")


if __name__ == "__main__":
    main()
