#!/usr/bin/env python3
"""Render the 1080p 30fps OpenAI/Anthropic-style Talyon-TradeBench v1.0 Presentational Announcement Video.

Uses headless Chromium (Playwright) driving `talyon_keynote_scene.html` frame-by-frame via `window.seekTo(t)`
and pipes crisp lossless frames straight into `ffmpeg` (`libx264`, `-crf 18`, `-pix_fmt yuv420p`, `+faststart`)
muxed with the studio-grade neural voiceover + warm ambient keynote soundtrack!

Outputs:
  docs/releases/social_cards/talyon_tradebench_v1_announcement.mp4
  web/public/benchmarks/talyon_tradebench_v1_announcement.mp4
  build/tradebench_v1/video/preview_frames/scene_1..6.png  (for visual QA!)
"""
from __future__ import annotations

import json
import pathlib
import shutil
import subprocess
import time

import imageio_ffmpeg
from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parents[3]
VID_BUILD = ROOT / "build" / "tradebench_v1" / "video"
SCENE_HTML = ROOT / "tools" / "tradebench" / "video" / "talyon_keynote_scene.html"
OUT_MP4 = ROOT / "docs" / "releases" / "social_cards" / "talyon_tradebench_v1_announcement.mp4"
WEB_MP4 = ROOT / "web" / "public" / "benchmarks" / "talyon_tradebench_v1_announcement.mp4"
PREV_DIR = VID_BUILD / "preview_frames"
FFMPEG = imageio_ffmpeg.get_ffmpeg_exe()
FPS = 30


def main() -> None:
    t0 = time.time()
    manifest = json.loads((VID_BUILD / "audio_manifest.json").read_text(encoding="utf-8"))
    audio_wav = pathlib.Path(manifest["master_audio_wav"])
    total_dur = float(manifest["total_duration_s"])
    timeline = manifest["scenes"]
    total_frames = int(round(total_dur * FPS))

    # Build a timeline-injected copy of the scene HTML
    html_src = SCENE_HTML.read_text(encoding="utf-8")
    inject = f"<script>window.__AUDIO_TIMELINE__ = {json.dumps(timeline)};</script>\n"
    html_live = html_src.replace("<script>", inject + "<script>", 1)
    live_html_path = VID_BUILD / "talyon_keynote_live.html"
    live_html_path.write_text(html_live, encoding="utf-8")

    PREV_DIR.mkdir(parents=True, exist_ok=True)
    OUT_MP4.parent.mkdir(parents=True, exist_ok=True)
    WEB_MP4.parent.mkdir(parents=True, exist_ok=True)

    # Pick exact midpoint frame of each scene for visual QA screenshots
    qa_frames = {}
    for idx, sc in enumerate(timeline, start=1):
        mid_f = int(round((0.58 * sc["end"] + 0.42 * sc["start"]) * FPS))
        qa_frames[mid_f] = PREV_DIR / f"scene_{idx}_{sc['id']}.png"

    print(f"Rendering {total_frames} frames ({total_dur:.2f}s @ {FPS}fps, 1920x1080) -> {OUT_MP4}", flush=True)

    ff_cmd = [
        FFMPEG, "-y", "-loglevel", "warning",
        "-f", "image2pipe", "-vcodec", "mjpeg", "-framerate", str(FPS), "-i", "-",
        "-i", str(audio_wav),
        "-c:v", "libx264", "-preset", "medium", "-crf", "18", "-pix_fmt", "yuv420p",
        "-c:a", "aac", "-b:a", "192k", "-ar", "48000",
        "-movflags", "+faststart",
        "-shortest",
        str(OUT_MP4),
    ]
    proc = subprocess.Popen(ff_cmd, stdin=subprocess.PIPE)
    assert proc.stdin is not None

    with sync_playwright() as p:
        browser = p.chromium.launch(headless=True)
        page = browser.new_page(viewport={"width": 1920, "height": 1080}, device_scale_factor=1)
        page.goto(live_html_path.as_uri(), wait_until="load")

        for f in range(total_frames):
            t = f / float(FPS)
            page.evaluate("(t) => window.seekTo(t)", t)
            if f in qa_frames:
                page.screenshot(path=str(qa_frames[f]), type="png")
            jpg = page.screenshot(type="jpeg", quality=94)
            proc.stdin.write(jpg)
            if (f + 1) % 300 == 0 or (f + 1) == total_frames:
                print(f"  rendered {f + 1}/{total_frames} frames ({(f + 1) / total_frames * 100:.0f}%, {time.time() - t0:.1f}s)", flush=True)

        browser.close()

    proc.stdin.close()
    rc = proc.wait()
    assert rc == 0, f"ffmpeg failed with rc={rc}"
    shutil.copy2(OUT_MP4, WEB_MP4)
    size_mb = OUT_MP4.stat().st_size / (1024 * 1024)
    print(f"VIDEO_OK {OUT_MP4.name} ({size_mb:.2f} MB, {total_dur:.2f}s, 1920x1080 @ {FPS}fps) in {time.time() - t0:.1f}s", flush=True)


if __name__ == "__main__":
    main()
