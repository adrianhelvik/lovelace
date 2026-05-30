import { Show, createMemo, type JSX } from "solid-js";
import {
  extractEnvelope,
  extractFilter,
  envelopePath,
  filterResponsePath,
  freqToX,
  xToFreq,
  withChainArg,
} from "../synthShape";

interface Props {
  /** The instrument / synth-out expression to visualize. */
  expression: string;
  /** When given, the filter curve becomes a draggable XY pad (x = cutoff,
   *  y = resonance) that rewrites the expression. Omit for a read-only view. */
  onChange?: (expression: string) => void;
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

  /** Map a pointer event over the filter SVG to a new cutoff (from x) and
   *  resonance (from y, top = full), and rewrite both into the expression. */
  function dragFilter(e: PointerEvent, svg: SVGSVGElement) {
    const f = filter();
    if (!f || !props.onChange) return;
    const r = svg.getBoundingClientRect();
    const x = ((e.clientX - r.left) / r.width) * W;
    const y = (e.clientY - r.top) / r.height; // 0 top … 1 bottom
    const cutoff = Math.round(xToFreq(x, W));
    const res = Math.max(0, Math.min(1, 1 - y));
    let next = withChainArg(props.expression, f.kind, "freq", 0, cutoff);
    next = withChainArg(next, f.kind, f.resKey ?? "res", 1, Math.round(res * 100) / 100);
    props.onChange(next);
  }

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
                  classList={{ "cursor-ew-resize touch-none": !!props.onChange }}
                  role="img"
                  aria-label={`${f().kind} response, cutoff ${hz()} Hz`}
                  on:pointerdown={
                    props.onChange
                      ? (e: PointerEvent & { currentTarget: SVGSVGElement }) => {
                          e.preventDefault();
                          e.currentTarget.setPointerCapture(e.pointerId);
                          dragFilter(e, e.currentTarget);
                        }
                      : undefined
                  }
                  on:pointermove={
                    props.onChange
                      ? (e: PointerEvent & { currentTarget: SVGSVGElement }) => {
                          if (e.currentTarget.hasPointerCapture(e.pointerId)) dragFilter(e, e.currentTarget);
                        }
                      : undefined
                  }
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
                  <Show when={props.onChange}>
                    <circle cx={cx()} cy="5" r="3" fill="var(--color-accent-bright)" stroke="var(--color-bg)" stroke-width="1" />
                  </Show>
                </svg>
                <figcaption class="text-[8px] text-(--color-text-muted) uppercase tracking-wider text-center mt-0.5">
                  {f().kind} · {hz()}Hz{props.onChange ? " · drag" : ""}
                </figcaption>
              </figure>
            );
          }}
        </Show>
      </div>
    </Show>
  );
}
