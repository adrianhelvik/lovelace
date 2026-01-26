Design APIs like Evan You, debug like Jon Gjengset, question the status quo like ThePrimeagen.

## Testing guidelines

- Tests and invariants are our most powerful tool for identifying bugs
- Tests should *never* assert that faulty behaviour is faulty
- A failing test is *always* better than a bug asserting that something is wrong
- When a test is failing, identify its root cause by tracing through the code from the call site. Is there a disconnect?

## Audio Debug Tools

Quick diagnosis of audio pipeline issues:

### Spectrum Analyzer
See what frequencies a synth produces:
```bash
cargo run --bin debug_spectrum -- 'sine(440hz)'
cargo run --bin debug_spectrum -- 'saw(440hz) -> lpf(1000hz)' --fundamental 440
```

### Harmonic Analysis
Verify harmonic content matches waveform type:
```bash
cargo run --bin debug_harmonics -- 'triangle(440hz)' --waveform triangle
cargo run --bin debug_harmonics -- 'saw(440hz)' --waveform saw
```

### Signal Graph Inspector
Check if filters are connected:
```bash
cargo run --bin debug_graph -- 'saw(440hz) -> lpf(1000hz)'
```

### A/B Comparison
Compare dry vs filtered signals:
```bash
cargo run --bin debug_compare -- 'saw(440hz)' 'saw(440hz) -> lpf(1000hz)'
```

### Waveform Visualizer
Visual sanity check of waveform shape:
```bash
cargo run --bin debug_waveform -- 'sine(440hz)' --samples 200
```

### Full Song Syntax
For full programs, use the complete syntax:
```bash
cargo run --bin debug_spectrum -- 'synth S = sine(440hz); pattern p { A4:1 }; track t { S plays p }; section m { t }; song s { section m { t } }; play(s)'
```
