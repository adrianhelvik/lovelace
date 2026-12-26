# Lovelace Performance Benchmark Results

Target: **>= 2.00x speedup** on every benchmark item while preserving or improving fidelity.

Hardware: `Apple M4` (10 cores, macOS-27.2-arm64-arm-64bit)

## Latest vs Baseline

- **Baseline**: `2026-12-26T12:52:23Z` (`8900b9ef`) — Baseline (v0.4.0 / strok 0.5.0)
- **Latest**: `2026-12-26T15:05:26Z` (`1d8405c4`) — Track 2: 2D rendering, shaders, finish & video pipe >=2x

| Benchmark | Category | Baseline (s) | Latest (s) | Speedup | Target (>=2.0x) | Fidelity |
|---|---|---:|---:|---:|:---:|:---|
| `music_instrumental` | music | 4.993 | 1.467 | **3.40x** | PASS | pass (SNR 100.27 dB) |
| `music_voice_physical` | music | 0.199 | 0.093 | **2.15x** | PASS | pass (SNR 77.8 dB) |
| `music_voice_ensemble` | music | 5.488 | 2.167 | **2.53x** | PASS | pass (SNR 80.7 dB) |
| `2d_vector_anim` | 2d | 1.208 | 0.563 | **2.15x** | PASS | pass (PSNR 38.43 dB) |
| `2d_path_effects` | 2d | 0.143 | 0.070 | **2.05x** | PASS | pass (PSNR 46.59 dB) |
| `2d_shader_finish` | 2d | 2.485 | 1.203 | **2.07x** | PASS | pass (PSNR 38.16 dB) |
| `3d_world_still` | 3d | 1.922 | 1.797 | **1.07x** | 53% | exact (PSNR inf dB) |
| `3d_world_anim` | 3d | 14.864 | 15.562 | **0.96x** | 48% | pass (PSNR 45.54 dB) |
| `mix_2d_av` | mix | 18.897 | 13.939 | **1.36x** | 68% | pass (PSNR 39.86 dB) |
| `mix_3d_av` | mix | 19.287 | 22.584 | **0.85x** | 43% | pass (PSNR 45.85 dB) |

## History

| Datetime (UTC) | Commit | Note | `music_instrumental` | `music_voice_physical` | `music_voice_ensemble` | `2d_vector_anim` | `2d_path_effects` | `2d_shader_finish` | `3d_world_still` | `3d_world_anim` | `mix_2d_av` | `mix_3d_av` |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `2026-12-26T12:52:23Z` | `8900b9ef` | Baseline (v0.4.0 / strok 0.5.0) | 4.993s (1.00x) | 0.199s (1.00x) | 5.488s (1.00x) | 1.208s (1.00x) | 0.143s (1.00x) | 2.485s (1.00x) | 1.922s (1.00x) | 14.864s (1.00x) | 18.897s (1.00x) | 19.287s (1.00x) |
| `2026-12-26T14:19:23Z` | `b8ea8135` | Track 1: Music & voice >=2x (parallel graph, native Accelerate vocoder, 1-FMA waveguide) | 1.446s (3.45x) | 0.092s (2.16x) | 1.900s (2.89x) | 1.179s (1.03x) | 0.146s (0.98x) | 2.476s (1.00x) | 1.923s (1.00x) | 14.908s (1.00x) | 16.123s (1.17x) | 19.275s (1.00x) |
| `2026-12-26T15:05:26Z` | `1d8405c4` | Track 2: 2D rendering, shaders, finish & video pipe >=2x | 1.467s (3.40x) | 0.093s (2.15x) | 2.167s (2.53x) | 0.563s (2.15x) | 0.070s (2.05x) | 1.203s (2.07x) | 1.797s (1.07x) | 15.562s (0.96x) | 13.939s (1.36x) | 22.584s (0.85x) |
