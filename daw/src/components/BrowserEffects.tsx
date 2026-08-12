import { For, Show, createMemo, type JSX } from "solid-js";

import { EFFECT_CATALOG, type UserEffectChain } from "../effects";
import type { EffectSpec } from "../types";

interface Props {
  targetTrackId: number | null;
  query: string;
  userEffectChains: UserEffectChain[];
  onAddEffect: (kind: string) => void;
  onAppendEffectChain: (chain: EffectSpec[]) => void;
  onRemoveUserEffectChain: (name: string) => void;
}

const EFFECT_MIME = "application/x-lovelace-effect";
const EFFECT_CHAIN_MIME = "application/x-lovelace-effect-chain";

function startDrag(
  event: DragEvent,
  mime: string,
  payload: string,
  label: string,
) {
  if (!event.dataTransfer) return;
  event.dataTransfer.setData(mime, payload);
  event.dataTransfer.setData("text/plain", label);
  event.dataTransfer.effectAllowed = "copy";
}

export default function BrowserEffects(props: Props): JSX.Element {
  const matches = (...fields: string[]) => {
    const query = props.query.trim().toLowerCase();
    return (
      query === "" || fields.some((field) => field.toLowerCase().includes(query))
    );
  };
  const filteredEffects = createMemo(() =>
    EFFECT_CATALOG.filter((effect) =>
      matches(effect.label, effect.description, effect.kind),
    ),
  );
  const filteredChains = createMemo(() =>
    props.userEffectChains.filter((chain) =>
      matches(chain.name, chain.description),
    ),
  );

  return (
    <>
      <Show when={filteredChains().length > 0}>
        <section>
          <div class="px-3 py-1.5 text-xs font-semibold text-(--color-text-dim) border-b border-(--color-border)/50">
            User chains
          </div>
          <ul class="py-0.5">
            <For each={filteredChains()}>
              {(chain) => (
                <li class="relative group/chain">
                  <button
                    class="w-full flex flex-col items-start px-4 py-1 text-left hover:bg-(--color-panel-hi) text-(--color-text-dim) hover:text-(--color-text) transition-colors cursor-grab active:cursor-grabbing disabled:opacity-40 disabled:cursor-not-allowed"
                    onClick={() => props.onAppendEffectChain(chain.chain)}
                    title={`${chain.description}\n\nClick to append, or drag onto a track header.`}
                    disabled={props.targetTrackId == null}
                    draggable={true}
                    onDragStart={(event) =>
                      startDrag(
                        event,
                        EFFECT_CHAIN_MIME,
                        JSON.stringify(chain.chain),
                        chain.name,
                      )
                    }
                  >
                    <span class="text-xs leading-tight">{chain.name}</span>
                    <span class="text-[10px] text-(--color-text-muted) truncate w-full leading-tight">
                      {chain.description}
                    </span>
                  </button>
                  <button
                    class="absolute right-1 top-1 w-4 h-4 rounded text-[10px] text-(--color-text-muted) hover:text-red-300 hover:bg-(--color-panel) opacity-0 group-hover/chain:opacity-100"
                    onClick={(event) => {
                      event.stopPropagation();
                      if (confirm(`Remove effect chain "${chain.name}"?`)) {
                        props.onRemoveUserEffectChain(chain.name);
                      }
                    }}
                    title="remove user chain"
                  >
                    ✕
                  </button>
                </li>
              )}
            </For>
          </ul>
        </section>
      </Show>
      <ul class="py-1">
        <For each={filteredEffects()}>
          {(effect) => (
            <li>
              <button
                class="w-full flex flex-col items-start px-3 py-1.5 text-left hover:bg-(--color-panel-hi) text-(--color-text-dim) hover:text-(--color-text) transition-colors cursor-grab active:cursor-grabbing disabled:opacity-40 disabled:cursor-not-allowed"
                onClick={() => props.onAddEffect(effect.kind)}
                title={`${effect.description}\n\nClick to append to “Apply to” track, or drag onto a track header.`}
                disabled={props.targetTrackId == null}
                draggable={true}
                onDragStart={(event) =>
                  startDrag(event, EFFECT_MIME, effect.kind, effect.label)
                }
              >
                <span class="text-xs leading-tight">{effect.label}</span>
                <span class="text-[10px] text-(--color-text-muted) truncate w-full leading-tight">
                  {effect.description}
                </span>
              </button>
            </li>
          )}
        </For>
      </ul>
      <Show
        when={
          filteredEffects().length === 0 && filteredChains().length === 0
        }
      >
        <p class="px-4 py-3 text-xs text-(--color-text-muted)">
          No effects or chains match “{props.query}”.
        </p>
      </Show>
    </>
  );
}
