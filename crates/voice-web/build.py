"""Build the playable voice as a folder that opens straight from disk.

python3 crates/voice-web/build.py [folder]
"""
import base64
import json
import pathlib
import shutil
import subprocess
import sys
import os

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent
TARGET = "wasm32-unknown-unknown"


def main():
    out = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "target" / "voice"
    out.mkdir(parents=True, exist_ok=True)
    # Rust from rustup knows the web target. Another one on the path may not.
    environment = dict(os.environ)
    if shutil.which("rustup"):
        rustc = subprocess.run(["rustup", "which", "rustc"], capture_output=True, text=True, check=True)
        environment["PATH"] = f"{pathlib.Path(rustc.stdout.strip()).parent}:{environment['PATH']}"
    subprocess.run(
        ["cargo", "build", "--release", "--target", TARGET, "-p", "lovelace-voice-web", "--target-dir", "target/web"],
        cwd=ROOT, env=environment, check=True,
    )
    encode = lambda path: base64.b64encode(path.read_bytes()).decode()
    engine = encode(ROOT / "target" / "web" / TARGET / "release" / "lovelace_voice_web.wasm")
    worklet = (HERE / "page" / "worklet.js").read_text()
    (out / "engine.js").write_text(f'const ENGINE="{engine}";\nconst WORKLET={json.dumps(worklet)};\n')
    for voice in (HERE.parent / "voice" / "voices").glob("*.voice"):
        (out / f"{voice.stem}.js").write_text(f'VOICES["{voice.stem}"]="{encode(voice)}";\n')
    shutil.copy(HERE / "page" / "index.html", out / "index.html")
    print(f"open {out / 'index.html'}")


if __name__ == "__main__":
    main()
