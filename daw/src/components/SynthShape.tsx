import { Show, createMemo, type JSX } from "solid-js";
import {
  extractEnvelope,
  extractFilter,
  envelopePath,
  filterResponsePath,
  freqToX,
} from "../synthShape";

interface Props {
  /** The instrument / synth-out expression to visualize. */
  expression: string;
}

const W = 132;
const H = 46;

/** A live picture of an instrument's two timbral shapes — the amplitude
 *  envelope and the filter's frequency response — read straight from its source
 *  expression. Renders nothing it can't parse, so it never shows a wrong curve.
 *  Reactive: as the knobs rewrite the expression, these redraw. */
export default function SynthShape(props: Props): JSX.Element {
  const env = createMemo(() => extractEnvelope(props.expression));
  const filter = createMemo(() => extractFilter(props.expression));

  return (
    <Show when={env() || filter()}>
      <div class="flex gap-2 flex-wrap mb-3">
        <Show when={env()}>
          {(e) => {
            const fmt = (s: number) => (s >= 1 ? `${s.toFixed(2)}s` : `${Math.round(s * 1000)}ms`);
            return (
              <figure class="bg-(--color-bg) border border-(--color-border) rounded p-1.5">
                <svg
                  width={W}
                  height={H}
                  viewBox={`0 0 ${W} ${H}`}
                  class="block"
                  role="img"
                  aria-label={`amplitude envelope: attack ${fmt(e().attack)}, decay ${fmt(e().decay)}, sustain ${e().sustain.toFixed(2)}, release ${fmt(e().release)}`}
                >
                  <line x1="2" y1={H - 2} x2={W - 2} y2={H - 2} stroke="var(--color-border-strong)" stroke-width="1" />
                  <path
                    d={`${envelopePath(e(), W, H)} L 2 ${H - 2} Z`}
                    fill="var(--color-accent)"
                    fill-opacity="0.12"
                    stroke="none"
                  />
                  <path d={envelopePath(e(), W, H)} fill="none" stroke="var(--color-accent-bright)" stroke-width="1.5" />
                </svg>
                <figcaption class="text-[8px] text-(--color-text-muted) uppercase tracking-wider text-center mt-0.5">
                  envelope
                </figcaption>
              </figure>
            );
          }}
        </Show>

        <Show when={filter()}>
          {(f) => {
            const cx = () => freqToX(f().cutoff, W);
            const hz = () => (f().cutoff >= 1000 ? `${(f().cutoff / 1000).toFixed(1)}k` : `${Math.round(f().cutoff)}`);
            return (
              <figure class="bg-(--color-bg) border border-(--color-border) rounded p-1.5">
                <svg
                  width={W}
                  height={H}
                  viewBox={`0 0 ${W} ${H}`}
                  class="block"
                  role="img"
                  aria-label={`${f().kind} response, cutoff ${hz()} Hz`}
                >
                  {/* 0 dB reference line (dbMin -36, dbMax 18 → 0 dB at this y) */}
                  <line
                    x1="2"
                    y1={H - 2 - (36 / 54) * (H - 4)}
                    x2={W - 2}
                    y2={H - 2 - (36 / 54) * (H - 4)}
                    stroke="var(--color-border)"
                    stroke-width="1"
                  />
                  <line x1={cx()} y1="2" x2={cx()} y2={H - 2} stroke="var(--color-accent)" stroke-width="1" stroke-dasharray="2 2" stroke-opacity="0.6" />
                  <path
                    d={`${filterResponsePath(f(), W, H)} L ${W - 2} ${H - 2} L 2 ${H - 2} Z`}
                    fill="var(--color-accent)"
                    fill-opacity="0.1"
                    stroke="none"
                  />
                  <path d={filterResponsePath(f(), W, H)} fill="none" stroke="var(--color-accent-bright)" stroke-width="1.5" />
                </svg>
                <figcaption class="text-[8px] text-(--color-text-muted) uppercase tracking-wider text-center mt-0.5">
                  {f().kind} · {hz()}Hz
                </figcaption>
              </figure>
            );
          }}
        </Show>
      </div>
    </Show>
  );
}
