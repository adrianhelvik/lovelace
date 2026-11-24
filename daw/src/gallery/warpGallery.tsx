import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import WarpEditor from "../components/WarpEditor";
import "../styles.css";

// A breakbeat of two bars at 92 BPM in a song at 120 BPM. Its hit on beat 6
// is 40 ms late, and a warp marker pulls it onto the beat.
const BPM = 92;
const beat = 60 / BPM;
const pattern = [0, 0.5, 1, 1.75, 2, 2.5, 3, 3.5];
const hitSeconds = [...pattern, ...pattern.map((b) => b + 4)].map((b) => b * beat + (b === 6 ? 0.04 : 0));
const duration = 8 * beat;
const peaks = Array.from({ length: 2000 }, (_, i) => {
  const t = (i / 2000) * duration;
  const since = Math.min(...hitSeconds.map((h) => (t >= h ? t - h : Infinity)));
  return Number.isFinite(since) ? 0.9 * Math.exp(-since / 0.09) + 0.04 : 0.02;
});

function Page() {
  // The hit of beat 6, the fifth of the second bar.
  const late = 6 * beat + 0.04;
  const [audio, setAudio] = createSignal(
    `warp(file("loops/amen 92.wav"), tempo: ${BPM}, markers: [{ at: ${(5 * beat).toFixed(3)}, beat: 5 }, { at: ${late.toFixed(3)}, beat: 6 }, { at: ${(7 * beat).toFixed(3)}, beat: 7 }])`,
  );
  return (
    <div style={{ position: "relative", height: "320px", margin: "16px" }}>
      <WarpEditor
        audio={audio()}
        title="Amen break"
        songBpm={120}
        beatsPerBar={4}
        onChange={setAudio}
        onEditVocal={() => {}}
        onClose={() => {}}
        analyze={() => Promise.resolve({
          duration_seconds: duration,
          hits: hitSeconds.map((seconds) => ({ seconds, strength: 0.9, rise_seconds: 0.001, bass: 0.7 })),
          tempo: { bpm: BPM, confidence: 0.8, bar_seconds: 4 * beat, first_downbeat_seconds: 0 },
        })}
        peaksOf={() => Promise.resolve({ left: peaks, right: null })}
      />
    </div>
  );
}

render(() => <Page />, document.getElementById("root")!);
