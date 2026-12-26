# Lovelace Performance Benchmark Results

Target: **>= 2.00x speedup** on every benchmark item while preserving or improving fidelity.

Hardware: `Apple M4` (10 cores, macOS-27.2-arm64-arm-64bit)

## Latest vs Baseline

- **Baseline**: `2026-12-26T12:52:23Z` (`8900b9ef`) — Baseline (v0.4.0 / strok 0.5.0)
- **Latest**: `2026-12-26T12:52:23Z` (`8900b9ef`) — Baseline (v0.4.0 / strok 0.5.0)

| Benchmark | Category | Baseline (s) | Latest (s) | Speedup | Target (>=2.0x) | Fidelity |
|---|---|---:|---:|---:|:---:|:---|
| `music_instrumental` | music | 4.993 | 4.993 | **1.00x** | 50% | - |
| `music_voice_physical` | music | 0.199 | 0.199 | **1.00x** | 50% | - |
| `music_voice_ensemble` | music | 5.488 | 5.488 | **1.00x** | 50% | - |
| `2d_vector_anim` | 2d | 1.208 | 1.208 | **1.00x** | 50% | - |
| `2d_path_effects` | 2d | 0.143 | 0.143 | **1.00x** | 50% | - |
| `2d_shader_finish` | 2d | 2.485 | 2.485 | **1.00x** | 50% | - |
| `3d_world_still` | 3d | 1.922 | 1.922 | **1.00x** | 50% | - |
| `3d_world_anim` | 3d | 14.864 | 14.864 | **1.00x** | 50% | - |
| `mix_2d_av` | mix | 18.897 | 18.897 | **1.00x** | 50% | - |
| `mix_3d_av` | mix | 19.287 | 19.287 | **1.00x** | 50% | - |

## History

| Datetime (UTC) | Commit | Note | `music_instrumental` | `music_voice_physical` | `music_voice_ensemble` | `2d_vector_anim` | `2d_path_effects` | `2d_shader_finish` | `3d_world_still` | `3d_world_anim` | `mix_2d_av` | `mix_3d_av` |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `2026-12-26T12:52:23Z` | `8900b9ef` | Baseline (v0.4.0 / strok 0.5.0) | 4.993s (1.00x) | 0.199s (1.00x) | 5.488s (1.00x) | 1.208s (1.00x) | 0.143s (1.00x) | 2.485s (1.00x) | 1.922s (1.00x) | 14.864s (1.00x) | 18.897s (1.00x) | 19.287s (1.00x) |
