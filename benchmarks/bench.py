#!/usr/bin/env python3
"""End-to-end performance & fidelity benchmark suite for Lovelace and Strøk.

Covers music synthesis (instrumental, physical voice, multi-voice ensemble),
2D vector/path/shader rendering, 3D ray-traced worlds, and audiovisual mixes.

Usage:
  python3 benchmarks/bench.py --build --save-ref --record --note "Baseline"
  python3 benchmarks/bench.py --build --record --note "Optimization pass"
  python3 benchmarks/bench.py --only music_ --runs 3
"""

from __future__ import annotations

import argparse
import array
import datetime as dt
import hashlib
import json
import math
import os
import platform
import shutil
import statistics
import subprocess
import sys
import time
import wave
from dataclasses import dataclass
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent
BENCH_DIR = ROOT / "benchmarks"
RESULTS_DIR = BENCH_DIR / "results"
REF_DIR = BENCH_DIR / ".ref"
OUT_DIR = BENCH_DIR / ".out"
LOVELACE_BIN = ROOT / "target" / "release" / "lovelace"
STROK_BIN = ROOT / "strok" / "target" / "release" / "strok"


@dataclass(frozen=True)
class BenchCase:
    name: str
    category: str
    description: str
    kind: str  # "wav" | "png" | "mp4"
    default_runs: int
    clear_song_cache: bool
    cmd_builder: Any


def make_cases() -> list[BenchCase]:
    return [
        BenchCase(
            name="music_instrumental",
            category="music",
            description="Paper Sun 36-bar full instrumental (.lace -> WAV)",
            kind="wav",
            default_runs=3,
            clear_song_cache=False,
            cmd_builder=lambda out: [
                str(LOVELACE_BIN),
                "examples/paper-sun/paper-sun.lace",
                "--render",
                "--full-song",
                "--output",
                str(out),
            ],
        ),
        BenchCase(
            name="music_voice_physical",
            category="music",
            description="Under the Ice physical vocal-fold synthesis (.lace -> WAV)",
            kind="wav",
            default_runs=5,
            clear_song_cache=False,
            cmd_builder=lambda out: [
                str(LOVELACE_BIN),
                "examples/voice/under-the-ice.lace",
                "--render",
                "--full-song",
                "--output",
                str(out),
            ],
        ),
        BenchCase(
            name="music_voice_ensemble",
            category="music",
            description="A Little Longer 3-part neural+revoiced harmony (.lace -> WAV)",
            kind="wav",
            default_runs=3,
            clear_song_cache=False,
            cmd_builder=lambda out: [
                str(LOVELACE_BIN),
                "examples/voice/a-little-longer.lace",
                "--render",
                "--full-song",
                "--output",
                str(out),
            ],
        ),
        BenchCase(
            name="2d_vector_anim",
            category="2d",
            description="Paper Sun orbit shot, 72 frames @ 1280x720 2D vector animation",
            kind="mp4",
            default_runs=3,
            clear_song_cache=False,
            cmd_builder=lambda out: [
                str(STROK_BIN),
                "-f",
                "examples/paper-sun/shots/orbit.strok",
                "animate",
                "--duration",
                "3",
                "--out",
                str(out),
            ],
        ),
        BenchCase(
            name="2d_path_effects",
            category="2d",
            description="Kelp 120 frames @ 640x448 Catmull-Rom + wave path effects",
            kind="mp4",
            default_runs=3,
            clear_song_cache=False,
            cmd_builder=lambda out: [
                str(STROK_BIN),
                "-f",
                "strok/examples/animation/kelp.strok",
                "animate",
                "--out",
                str(out),
            ],
        ),
        BenchCase(
            name="2d_shader_finish",
            category="2d",
            description="Fjord 48 frames @ 1280x720 WGSL shaders + bloom/grade/grain finish",
            kind="mp4",
            default_runs=3,
            clear_song_cache=False,
            cmd_builder=lambda out: [
                str(STROK_BIN),
                "-f",
                "strok/examples/animation/fjord.strok",
                "animate",
                "--duration",
                "2",
                "--out",
                str(out),
            ],
        ),
        BenchCase(
            name="3d_world_still",
            category="3d",
            description="Make It Real 3D room still @ 1280x720 (ray-traced + denoised + 2D overlay)",
            kind="png",
            default_runs=3,
            clear_song_cache=False,
            cmd_builder=lambda out: [
                str(STROK_BIN),
                "-f",
                "benchmarks/scenes/make-it-real-3d.strok",
                "render",
                "--at",
                "16.8s",
                "--out",
                str(out),
            ],
        ),
        BenchCase(
            name="3d_world_anim",
            category="3d",
            description="Make It Real 3D room 10-frame animation @ 1280x720",
            kind="mp4",
            default_runs=2,
            clear_song_cache=False,
            cmd_builder=lambda out: [
                str(STROK_BIN),
                "-f",
                "benchmarks/scenes/make-it-real-3d.strok",
                "animate",
                "--range",
                "9.6s..10.8s",
                "--fps",
                "8",
                "--out",
                str(out),
            ],
        ),
        BenchCase(
            name="mix_2d_av",
            category="mix",
            description="Paper Sun 0..8 bars (cold .lace audio + FFT stems + 48fps 2D sequence + MP4)",
            kind="mp4",
            default_runs=2,
            clear_song_cache=True,
            cmd_builder=lambda out: [
                str(STROK_BIN),
                "-f",
                "examples/paper-sun/paper-sun.strok",
                "animate",
                "--range",
                "0bars..8bars",
                "--out",
                str(out),
            ],
        ),
        BenchCase(
            name="mix_3d_av",
            category="mix",
            description="Make It Real 3.5..5 bars @ 4fps (cold .lace audio + 2D-to-3D hybrid + MP4)",
            kind="mp4",
            default_runs=2,
            clear_song_cache=True,
            cmd_builder=lambda out: [
                str(STROK_BIN),
                "-f",
                "examples/make-it-real/make-it-real.strok",
                "animate",
                "--range",
                "3.5bars..5bars",
                "--fps",
                "4",
                "--out",
                str(out),
            ],
        ),
    ]


def clear_strok_song_cache() -> None:
    home = Path.home()
    candidates = [
        home / "Library" / "Caches" / "strok" / "songs",
        home / ".cache" / "strok" / "songs",
    ]
    for cache_dir in candidates:
        if cache_dir.is_dir():
            for entry in cache_dir.glob("*.song"):
                try:
                    entry.unlink()
                except OSError:
                    pass


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def read_wav_f32(path: Path) -> tuple[int, int, list[float]]:
    with wave.open(str(path), "rb") as w:
        sr = w.getframerate()
        ch = w.getnchannels()
        sw = w.getsampwidth()
        raw = w.readframes(w.getnframes())
    if sw == 2:
        arr = array.array("h")
        arr.frombytes(raw)
        if sys.byteorder != "little":
            arr.byteswap()
        scale = 1.0 / 32768.0
        samples = [v * scale for v in arr]
    elif sw == 3:
        samples = []
        scale = 1.0 / 8388608.0
        for i in range(0, len(raw), 3):
            b0, b1, b2 = raw[i], raw[i + 1], raw[i + 2]
            val = b0 | (b1 << 8) | (b2 << 16)
            if val & 0x800000:
                val -= 0x1000000
            samples.append(val * scale)
    elif sw == 4:
        arr = array.array("i")
        arr.frombytes(raw)
        if sys.byteorder != "little":
            arr.byteswap()
        scale = 1.0 / 2147483648.0
        samples = [v * scale for v in arr]
    else:
        raise ValueError(f"Unsupported WAV sample width: {sw}")
    return sr, ch, samples


def analyze_wav(path: Path, ref_path: Path | None) -> dict[str, Any]:
    sr, ch, samples = read_wav_f32(path)
    n = len(samples)
    rms = math.sqrt(sum(s * s for s in samples) / max(n, 1))
    peak = max((abs(s) for s in samples), default=0.0)
    info: dict[str, Any] = {
        "sample_rate": sr,
        "channels": ch,
        "num_frames": n // max(ch, 1),
        "duration_s": round(n / max(ch * sr, 1), 4),
        "rms": round(rms, 6),
        "peak": round(peak, 6),
        "sha256": sha256_file(path),
    }
    if ref_path and ref_path.exists():
        rsr, rch, rsamples = read_wav_f32(ref_path)
        if sr != rsr or ch != rch or len(samples) != len(rsamples):
            info["fidelity"] = {
                "status": "mismatch_shape",
                "ref_frames": len(rsamples) // max(rch, 1),
            }
        else:
            max_diff = 0.0
            sum_sq_err = 0.0
            sum_sq_ref = 0.0
            for a, b in zip(samples, rsamples):
                d = abs(a - b)
                if d > max_diff:
                    max_diff = d
                sum_sq_err += d * d
                sum_sq_ref += b * b
            rmse = math.sqrt(sum_sq_err / max(len(samples), 1))
            if sum_sq_err == 0.0:
                snr_db = float("inf")
            else:
                snr_db = 10.0 * math.log10(max(sum_sq_ref, 1e-20) / sum_sq_err)
            ok = (sum_sq_err == 0.0) or (snr_db >= 60.0 and max_diff <= 0.01)
            info["fidelity"] = {
                "status": "exact" if sum_sq_err == 0.0 else ("pass" if ok else "FAIL"),
                "max_abs_diff": round(max_diff, 8),
                "rmse": round(rmse, 8),
                "snr_db": "inf" if math.isinf(snr_db) else round(snr_db, 2),
            }
    return info


def decode_image_rgba(path: Path) -> tuple[int, int, bytes]:
    probe = subprocess.run(
        [
            "ffprobe",
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "json",
            str(path),
        ],
        capture_output=True,
        text=True,
        check=True,
    )
    stream = json.loads(probe.stdout)["streams"][0]
    w, h = int(stream["width"]), int(stream["height"])
    raw = subprocess.run(
        [
            "ffmpeg",
            "-v",
            "error",
            "-i",
            str(path),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-",
        ],
        capture_output=True,
        check=True,
    ).stdout
    return w, h, raw


def compare_rgb_bytes(
    a: bytes,
    b: bytes,
    min_psnr: float = 40.0,
    max_mad: float = 1.5,
) -> dict[str, Any]:
    if len(a) != len(b):
        return {"status": "mismatch_size"}
    if a == b:
        return {
            "status": "exact",
            "psnr_db": "inf",
            "mean_abs_diff": 0.0,
            "max_diff": 0,
        }
    total_abs = 0
    total_sq = 0
    max_diff = 0
    # Use memoryview / zip over bytes (fast enough for a few frames)
    for x, y in zip(a, b):
        d = x - y if x >= y else y - x
        if d:
            total_abs += d
            total_sq += d * d
            if d > max_diff:
                max_diff = d
    n = max(len(a), 1)
    mean_abs = total_abs / n
    mse = total_sq / n
    psnr = float("inf") if mse == 0.0 else 10.0 * math.log10((255.0 * 255.0) / mse)
    ok = psnr >= min_psnr and mean_abs <= max_mad
    return {
        "status": "pass" if ok else "FAIL",
        "psnr_db": "inf" if math.isinf(psnr) else round(psnr, 2),
        "mean_abs_diff": round(mean_abs, 4),
        "max_diff": max_diff,
    }


def analyze_png(path: Path, ref_path: Path | None) -> dict[str, Any]:
    w, h, raw = decode_image_rgba(path)
    info: dict[str, Any] = {
        "width": w,
        "height": h,
        "sha256": sha256_file(path),
    }
    if ref_path and ref_path.exists():
        rw, rh, rraw = decode_image_rgba(ref_path)
        if (w, h) != (rw, rh):
            info["fidelity"] = {"status": "mismatch_shape"}
        else:
            info["fidelity"] = compare_rgb_bytes(raw, rraw)
    return info


def extract_mp4_sample_frames(path: Path, indices: list[int]) -> list[bytes]:
    expr = "+".join(f"eq(n\\,{i})" for i in indices)
    raw = subprocess.run(
        [
            "ffmpeg",
            "-v",
            "error",
            "-i",
            str(path),
            "-vf",
            f"select='{expr}'",
            "-fps_mode",
            "passthrough",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-",
        ],
        capture_output=True,
        check=True,
    ).stdout
    return [raw]


def analyze_mp4(path: Path, ref_path: Path | None) -> dict[str, Any]:
    probe = subprocess.run(
        [
            "ffprobe",
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,width,height,nb_frames,r_frame_rate,duration",
            "-of",
            "json",
            str(path),
        ],
        capture_output=True,
        text=True,
        check=True,
    )
    streams = json.loads(probe.stdout).get("streams", [])
    vstreams = [s for s in streams if s.get("codec_type") == "video"]
    astreams = [s for s in streams if s.get("codec_type") == "audio"]
    vs = vstreams[0]
    nb_frames = int(vs.get("nb_frames", 0))
    info: dict[str, Any] = {
        "width": int(vs["width"]),
        "height": int(vs["height"]),
        "nb_frames": nb_frames,
        "has_audio": bool(astreams),
        "size_bytes": path.stat().st_size,
    }
    if ref_path and ref_path.exists():
        rprobe = subprocess.run(
            [
                "ffprobe",
                "-v",
                "error",
                "-show_entries",
                "stream=codec_type,width,height,nb_frames",
                "-of",
                "json",
                str(ref_path),
            ],
            capture_output=True,
            text=True,
            check=True,
        )
        rstreams = json.loads(rprobe.stdout).get("streams", [])
        rvs = [s for s in rstreams if s.get("codec_type") == "video"][0]
        if (
            int(rvs["width"]) != info["width"]
            or int(rvs["height"]) != info["height"]
            or int(rvs.get("nb_frames", 0)) != nb_frames
        ):
            info["fidelity"] = {"status": "mismatch_shape"}
        else:
            sample_idxs = sorted({0, max(0, nb_frames // 2), max(0, nb_frames - 1)})
            a_raw = extract_mp4_sample_frames(path, sample_idxs)[0]
            b_raw = extract_mp4_sample_frames(ref_path, sample_idxs)[0]
            # Lossy H.264 baseline itself sits ~34-36.4 dB (MAD up to 2.39) from
            # lossless renders on busy/grainy frames, so allow inter-encode delta
            # down to 37.5 dB / MAD 2.5 while keeping lossless PNG strictly at
            # 40 dB / MAD 1.5.
            cmp_res = compare_rgb_bytes(a_raw, b_raw, min_psnr=37.5, max_mad=2.5)
            info["fidelity"] = cmp_res
    return info


def build_release() -> None:
    print("Building release binaries (lovelace + strok)...", flush=True)
    subprocess.run(
        ["cargo", "build", "--release", "--bin", "lovelace"],
        cwd=ROOT,
        check=True,
    )
    subprocess.run(
        ["cargo", "build", "--release", "--manifest-path", "strok/Cargo.toml", "--bin", "strok"],
        cwd=ROOT,
        check=True,
    )


def git_info() -> dict[str, Any]:
    def run_git(*args: str) -> str:
        p = subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True)
        return p.stdout.strip() if p.returncode == 0 else ""

    return {
        "commit": run_git("rev-parse", "--short", "HEAD"),
        "commit_full": run_git("rev-parse", "HEAD"),
        "branch": run_git("rev-parse", "--abbrev-ref", "HEAD"),
        "dirty": bool(run_git("status", "--porcelain")),
    }


def cpu_info() -> dict[str, Any]:
    brand = platform.processor()
    if platform.system() == "Darwin":
        p = subprocess.run(
            ["sysctl", "-n", "machdep.cpu.brand_string"],
            capture_output=True,
            text=True,
        )
        if p.returncode == 0 and p.stdout.strip():
            brand = p.stdout.strip()
    return {
        "os": platform.platform(),
        "machine": platform.machine(),
        "cpu": brand,
        "cores": os.cpu_count(),
    }


def load_baseline() -> dict[str, Any] | None:
    if not RESULTS_DIR.is_dir():
        return None
    files = sorted(RESULTS_DIR.glob("*.json"))
    if not files:
        return None
    with files[0].open("r", encoding="utf-8") as f:
        return json.load(f)


def regenerate_results_md() -> None:
    files = sorted(RESULTS_DIR.glob("*.json"))
    if not files:
        return
    runs = [json.loads(p.read_text(encoding="utf-8")) for p in files]
    baseline = runs[0]
    latest = runs[-1]
    base_benches = baseline["benchmarks"]

    lines: list[str] = []
    lines.append("# Lovelace Performance Benchmark Results\n")
    lines.append(
        "Target: **>= 2.00x speedup** on every benchmark item while preserving or improving fidelity.\n"
    )
    sys_info = latest.get("system", {})
    lines.append(
        f"Hardware: `{sys_info.get('cpu', 'unknown')}` ({sys_info.get('cores', '?')} cores, {sys_info.get('os', '')})\n"
    )

    lines.append("## Latest vs Baseline\n")
    lines.append(
        f"- **Baseline**: `{baseline['timestamp']}` (`{baseline['git']['commit']}`) — {baseline.get('note', '')}"
    )
    lines.append(
        f"- **Latest**: `{latest['timestamp']}` (`{latest['git']['commit']}`) — {latest.get('note', '')}\n"
    )
    lines.append(
        "| Benchmark | Category | Baseline (s) | Latest (s) | Speedup | Target (>=2.0x) | Fidelity |"
    )
    lines.append("|---|---|---:|---:|---:|:---:|:---|")
    all_names = list(base_benches.keys())
    for name in latest["benchmarks"]:
        if name not in all_names:
            all_names.append(name)

    for name in all_names:
        b = base_benches.get(name)
        cur = latest["benchmarks"].get(name)
        cat = (cur or b)["category"]
        b_med = b["median_s"] if b else None
        c_med = cur["median_s"] if cur else None
        if b_med is not None and c_med is not None and c_med > 0:
            sp = b_med / c_med
            sp_str = f"**{sp:.2f}x**"
            ok = "PASS" if sp >= 2.0 else f"{sp / 2.0 * 100:.0f}%"
        else:
            sp_str = "-"
            ok = "-"
        fid = "-"
        if cur and "fidelity" in cur.get("output", {}):
            fobj = cur["output"]["fidelity"]
            st = fobj.get("status", "?")
            if "snr_db" in fobj:
                fid = f"{st} (SNR {fobj['snr_db']} dB)"
            elif "psnr_db" in fobj:
                fid = f"{st} (PSNR {fobj['psnr_db']} dB)"
            else:
                fid = st
        b_s = f"{b_med:.3f}" if b_med is not None else "-"
        c_s = f"{c_med:.3f}" if c_med is not None else "-"
        lines.append(f"| `{name}` | {cat} | {b_s} | {c_s} | {sp_str} | {ok} | {fid} |")

    lines.append("\n## History\n")
    header = "| Datetime (UTC) | Commit | Note | " + " | ".join(f"`{n}`" for n in all_names) + " |"
    sep = "|---|---|---|" + "|".join("---:" for _ in all_names) + "|"
    lines.append(header)
    lines.append(sep)
    for run in runs:
        row = [
            f"`{run['timestamp']}`",
            f"`{run['git']['commit']}`",
            run.get("note", "").replace("|", "/"),
        ]
        for n in all_names:
            item = run["benchmarks"].get(n)
            if item is None:
                row.append("-")
            else:
                med = item["median_s"]
                b = base_benches.get(n)
                if b and med > 0:
                    row.append(f"{med:.3f}s ({b['median_s'] / med:.2f}x)")
                else:
                    row.append(f"{med:.3f}s")
        lines.append("| " + " | ".join(row) + " |")

    (BENCH_DIR / "RESULTS.md").write_text("\n".join(lines) + "\n", encoding="utf-8")


def main() -> int:
    parser = argparse.ArgumentParser(description="Run Lovelace + Strøk performance benchmarks")
    parser.add_argument("--build", action="store_true", help="Build release binaries first")
    parser.add_argument("--only", type=str, default="", help="Substring filter on benchmark name/category")
    parser.add_argument("--runs", type=int, default=0, help="Override run count per benchmark")
    parser.add_argument("--save-ref", action="store_true", help="Save outputs into benchmarks/.ref/ for fidelity checks")
    parser.add_argument("--record", action="store_true", help="Write datetime-stamped JSON + update benchmarks/RESULTS.md")
    parser.add_argument("--note", type=str, default="", help="Note recorded in the benchmark result")
    args = parser.parse_args()

    if args.build:
        build_release()

    if not LOVELACE_BIN.exists() or not STROK_BIN.exists():
        print("Release binaries not found; run with --build first.", file=sys.stderr)
        return 1

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    if args.save_ref:
        REF_DIR.mkdir(parents=True, exist_ok=True)

    cases = make_cases()
    if args.only:
        needle = args.only.lower()
        cases = [c for c in cases if needle in c.name.lower() or needle in c.category.lower()]
        if not cases:
            print(f"No benchmarks match '{args.only}'", file=sys.stderr)
            return 1

    baseline = load_baseline()
    base_benches = baseline["benchmarks"] if baseline else {}

    now_utc = dt.datetime.now(dt.timezone.utc)
    ts_iso = now_utc.strftime("%Y-%m-%dT%H:%M:%SZ")
    ts_file = now_utc.strftime("%Y-%m-%dT%H-%M-%SZ")

    results: dict[str, Any] = {}
    any_fidelity_fail = False

    print(f"\nRunning {len(cases)} benchmarks at {ts_iso}\n", flush=True)
    print(f"{'Benchmark':24s} {'Cat':6s} {'Median':>9s} {'Min':>9s} {'Max':>9s} {'Speedup':>9s}  Fidelity")
    print("-" * 88)

    for case in cases:
        runs = args.runs if args.runs > 0 else case.default_runs
        out_path = OUT_DIR / f"{case.name}.{case.kind}"
        ref_path = REF_DIR / f"{case.name}.{case.kind}"

        times: list[float] = []
        for r in range(runs):
            if case.clear_song_cache:
                clear_strok_song_cache()
            if out_path.exists():
                out_path.unlink()
            cmd = case.cmd_builder(out_path)
            t0 = time.perf_counter()
            proc = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True)
            elapsed = time.perf_counter() - t0
            if proc.returncode != 0:
                print(f"FAIL {case.name} (run {r + 1}/{runs}): rc={proc.returncode}", file=sys.stderr)
                print(proc.stderr, file=sys.stderr)
                return 1
            times.append(elapsed)

        if args.save_ref:
            shutil.copy2(out_path, ref_path)

        if case.kind == "wav":
            out_info = analyze_wav(out_path, None if args.save_ref else ref_path)
        elif case.kind == "png":
            out_info = analyze_png(out_path, None if args.save_ref else ref_path)
        elif case.kind == "mp4":
            out_info = analyze_mp4(out_path, None if args.save_ref else ref_path)
        else:
            out_info = {}

        med = statistics.median(times)
        mn = min(times)
        mx = max(times)

        b = base_benches.get(case.name)
        sp_str = f"{b['median_s'] / med:6.2f}x" if b and med > 0 else "   base"

        fid_str = "saved-ref" if args.save_ref else "-"
        if "fidelity" in out_info:
            fobj = out_info["fidelity"]
            st = fobj.get("status", "?")
            if st == "FAIL" or st.startswith("mismatch"):
                any_fidelity_fail = True
            if "snr_db" in fobj:
                fid_str = f"{st} (SNR {fobj['snr_db']} dB, max {fobj['max_abs_diff']})"
            elif "psnr_db" in fobj:
                fid_str = f"{st} (PSNR {fobj['psnr_db']} dB, mad {fobj['mean_abs_diff']})"
            else:
                fid_str = st

        print(
            f"{case.name:24s} {case.category:6s} {med:8.3f}s {mn:8.3f}s {mx:8.3f}s {sp_str:>9s}  {fid_str}",
            flush=True,
        )

        results[case.name] = {
            "category": case.category,
            "description": case.description,
            "runs": runs,
            "times_s": [round(t, 4) for t in times],
            "median_s": round(med, 4),
            "min_s": round(mn, 4),
            "max_s": round(mx, 4),
            "output": out_info,
        }

    if args.record:
        RESULTS_DIR.mkdir(parents=True, exist_ok=True)
        payload = {
            "timestamp": ts_iso,
            "note": args.note,
            "git": git_info(),
            "system": cpu_info(),
            "benchmarks": results,
        }
        out_json = RESULTS_DIR / f"{ts_file}.json"
        out_json.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
        regenerate_results_md()
        print(f"\nRecorded results to {out_json.relative_to(ROOT)} and benchmarks/RESULTS.md")

    if any_fidelity_fail:
        print("\nWARNING: One or more benchmarks failed fidelity checks!", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
