#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12,<3.14"
# dependencies = ["numpy==2.5.5", "onnx==1.24.0", "onnxruntime==1.32.0"]
# ///
"""Install the local Kokoro voice pack used by Lovelace."""

import argparse
import hashlib
import os
import shutil
import sys
import tempfile
import time
from http.client import IncompleteRead
from pathlib import Path
from urllib.error import HTTPError, URLError
from urllib.request import urlopen

import onnx
import onnxruntime
from onnx import TensorProto, helper

REPOSITORY = "https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX"
REVISION = "1939ad2a8e416c0acfeecc08a694d14ef25f2231"
PACK = "kokoro-82m-v1.0"
APP_ID = "com.lovelace.daw"
RUNTIME_LIBRARIES = {
    "darwin": ("libonnxruntime.1.32.0.dylib", "libonnxruntime.dylib"),
    "linux": ("libonnxruntime.so.1.32.0", "libonnxruntime.so"),
    "win32": ("onnxruntime.dll", "onnxruntime.dll"),
}
ARTIFACTS = {
    "onnx/model.onnx": "8fbea51ea711f2af382e88c833d9e288c6dc82ce5e98421ea61c058ce21a34cb",
    "voices/af_bella.bin": "f69d836209b78eb8c66e75e3cda491e26ea838a3674257e9d4e5703cbaf55c8b",
    "voices/af_heart.bin": "d583ccff3cdca2f7fae535cb998ac07e9fcb90f09737b9a41fa2734ec44a8f0b",
    "voices/af_nicole.bin": "cd2191ab31b914ed7b318416b0e4440fdf392ddad9106a060819aa600a64f59a",
    "voices/am_michael.bin": "1d1f21dd8da39c30705cd4c75d039d265e9bc4a2a93ed09bc9e1b1225eb95ba1",
}
APACHE_LICENSE = "https://www.apache.org/licenses/LICENSE-2.0.txt"
APACHE_HASH = "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30"
GRAPH_NAMES = {
    "duration": "/encoder/Gather_output_0",
    "f0": "/encoder/Reshape_output_0",
    "energy": "/encoder/Reshape_1_output_0",
    "tokens": "/encoder/text_encoder/Transpose_2_output_0",
    "features": "/encoder/MatMul_1_output_0",
    "acoustic": "/decoder/decoder/decode.3/Div_4_output_0",
}
SHAPES = {
    "duration": ["tokens"],
    "f0": [1, "pitch_frames"],
    "energy": [1, "pitch_frames"],
    "tokens": [1, 512, "tokens"],
    "features": [1, 512, "frames"],
    "acoustic": [1, 512, "pitch_frames"],
    "input_ids": [1, "tokens"],
    "speed": [1],
    "style": [1, 256],
    "waveform": [1, "samples"],
}


def download(url, destination):
    for attempt in range(3):
        try:
            with urlopen(url, timeout=180) as source, destination.open("wb") as target:
                shutil.copyfileobj(source, target)
            return
        except (URLError, TimeoutError, ConnectionError, IncompleteRead) as error:
            if isinstance(error, HTTPError) and error.code not in {
                408,
                429,
                500,
                502,
                503,
                504,
            }:
                raise
            if attempt == 2:
                raise OSError(
                    f"Could not download {destination.name}. {error}"
                ) from error
            print(f"Retrying download of {destination.name}", flush=True)
            time.sleep(2**attempt)


def get_verified(url, destination, expected, local=None):
    if local is None:
        download(url, destination)
    else:
        shutil.copyfile(local, destination)
    with destination.open("rb") as artifact:
        actual = hashlib.file_digest(artifact, "sha256").hexdigest()
    if actual != expected:
        raise ValueError(f"SHA-256 mismatch for {destination.name}")


def tensor_spec(name):
    dtype = (
        TensorProto.INT64 if name in ("input_ids", "duration") else TensorProto.FLOAT
    )
    return helper.make_tensor_value_info(name, dtype, SHAPES[name])


def export_graph(source, destination, inputs, outputs):
    # Walk backwards from the selected outputs, stopping where Lovelace supplies
    # the decoder controls instead of taking them from the encoder.
    boundaries = {GRAPH_NAMES.get(name, name) for name in inputs}
    needed = {GRAPH_NAMES.get(name, name) for name in outputs}
    nodes = []
    for node in reversed(source.graph.node):
        if (needed - boundaries).intersection(node.output):
            nodes.append(node)
            needed.update(node.input)
    graph = helper.make_graph(
        reversed(nodes),
        destination.stem,
        [tensor_spec(name) for name in inputs],
        [tensor_spec(name) for name in outputs],
        initializer=[item for item in source.graph.initializer if item.name in needed],
    )
    names = {
        GRAPH_NAMES[name]: name for name in (*inputs, *outputs) if name in GRAPH_NAMES
    }
    for node in graph.node:
        for values in (node.input, node.output):
            for index, value in enumerate(values):
                values[index] = names.get(value, value)
    model = helper.make_model(
        graph, opset_imports=source.opset_import, ir_version=source.ir_version
    )
    onnx.checker.check_model(model)
    onnx.save(model, destination)


def copy_runtime(destination):
    wheel = Path(onnxruntime.__file__).parent
    source_name, installed_name = RUNTIME_LIBRARIES[sys.platform]
    source = wheel / "capi" / source_name
    if not source.is_file():
        raise ValueError(
            f"The ONNX Runtime wheel does not provide {source_name} on this platform"
        )
    shutil.copy2(source, destination / installed_name)
    shutil.copyfile(wheel / "LICENSE", destination / "ONNX-Runtime-LICENSE.txt")
    shutil.copyfile(
        wheel / "ThirdPartyNotices.txt",
        destination / "ONNX-Runtime-ThirdPartyNotices.txt",
    )


def already_installed(destination):
    notice = destination / "Kokoro-NOTICE.txt"
    if not notice.is_file() or REVISION not in notice.read_text(encoding="utf-8"):
        return False
    expected = [
        "encoder.onnx",
        "acoustic.onnx",
        "synth.onnx",
        "Kokoro-LICENSE.txt",
        "ONNX-Runtime-LICENSE.txt",
        "ONNX-Runtime-ThirdPartyNotices.txt",
        RUNTIME_LIBRARIES[sys.platform][1],
        *(Path(path).name for path in ARTIFACTS if path.startswith("voices/")),
    ]
    return all(
        path.is_file() and path.stat().st_size
        for path in map(destination.joinpath, expected)
    )


def install(destination, source_dir):
    if sys.platform not in RUNTIME_LIBRARIES:
        raise ValueError(f"ONNX Runtime packaging is unavailable for {sys.platform}")
    if already_installed(destination):
        print(f"Local Kokoro voices are already installed in {destination}")
        return
    if destination.exists() or destination.is_symlink():
        raise ValueError(
            f"{destination} already exists. Choose a fresh LOVELACE_VOICE_DIR or move it aside"
        )
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(
        prefix=f".{PACK}-", dir=destination.parent
    ) as staging:
        work = Path(staging)
        pack = work / "pack"
        pack.mkdir()
        for path, digest in ARTIFACTS.items():
            filename = Path(path).name
            target = work / filename if path.startswith("onnx/") else pack / filename
            local = source_dir / filename if source_dir is not None else None
            print(f"Verifying {filename}", flush=True)
            get_verified(
                f"{REPOSITORY}/resolve/{REVISION}/{path}", target, digest, local
            )
        license_file = source_dir / "Kokoro-LICENSE.txt" if source_dir else None
        if license_file and not license_file.is_file():
            license_file = None
        get_verified(
            APACHE_LICENSE, pack / "Kokoro-LICENSE.txt", APACHE_HASH, license_file
        )
        print(
            "Preparing the encoder, acoustic model and waveform synthesizer", flush=True
        )
        graph = onnx.load(work / "model.onnx")
        export_graph(
            graph,
            pack / "encoder.onnx",
            ("input_ids", "style", "speed"),
            ("duration", "tokens", "f0", "energy"),
        )
        export_graph(
            graph,
            pack / "acoustic.onnx",
            ("features", "f0", "energy", "style"),
            ("acoustic",),
        )
        export_graph(
            graph, pack / "synth.onnx", ("acoustic", "f0", "style"), ("waveform",)
        )
        copy_runtime(pack)
        (pack / "Kokoro-NOTICE.txt").write_text(
            "Kokoro-82M v1.0 by hexgrad (https://huggingface.co/hexgrad/Kokoro-82M).\n"
            f"ONNX export and voice data by ONNX Community ({REPOSITORY}/tree/{REVISION}).\n"
            "The voice data is unchanged. Lovelace split the ONNX graph into encoder, acoustic model and waveform synthesizer.\n"
            "The model and voice data are licensed under Apache-2.0 (see Kokoro-LICENSE.txt).\n",
            encoding="utf-8",
        )
        # Publish the complete pack under a lock shared by concurrent installers.
        lock = destination.with_name(f".{destination.name}.installing")
        with lock.open("x"):
            pass
        try:
            if destination.exists() or destination.is_symlink():
                raise ValueError(f"{destination} already exists")
            pack.rename(destination)
        finally:
            lock.unlink()
    print(f"Installed local Kokoro voices in {destination}")


def data_home(home):
    """Match the native renderer's local application data directory."""
    if sys.platform == "darwin":
        return home / "Library/Application Support"
    if sys.platform == "win32":
        custom = Path(os.environ.get("LOCALAPPDATA", ""))
        return custom if custom.is_absolute() else home / "AppData/Local"
    custom = Path(os.environ.get("XDG_DATA_HOME", ""))
    return custom if custom.is_absolute() else home / ".local/share"


def voice_pack_dir():
    override = os.environ.get("LOVELACE_VOICE_DIR")
    if override is not None:
        return Path(override)
    profile = os.environ.get("USERPROFILE" if sys.platform == "win32" else "HOME")
    if not profile:
        raise ValueError("Set LOVELACE_VOICE_DIR to an absolute path")
    home = Path(profile)
    installed = data_home(home) / APP_ID / "voices" / PACK
    legacy = home / ".cache/lovelace/voices" / PACK
    if not installed.exists() and legacy.is_dir():
        return legacy
    return installed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--source-dir",
        type=Path,
        help="Reuse hash-verified model.onnx and voice .bin files",
    )
    options = parser.parse_args()
    try:
        destination = voice_pack_dir()
        if not destination.is_absolute():
            parser.error("LOVELACE_VOICE_DIR must be an absolute path")
        install(destination, options.source_dir)
    except (OSError, ValueError, onnx.checker.ValidationError) as error:
        parser.exit(1, f"Voice installation failed: {error}\n")


if __name__ == "__main__":
    main()
