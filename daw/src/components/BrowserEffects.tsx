import { For, Show, createMemo, type JSX } from "solid-js";

import { EFFECT_CATALOG, type UserEffectChain } from "../effects";
import { confirmAction } from "../choiceDialog";
import { menuItem, openContextMenu } from "../contextMenu";
import type { EffectSpec } from "../types";
import UiIcon from "./UiIcon";

interface Props {
  targetTrackId: number | null;
  query: string;
  userEffectChains: UserEffectChain[];
  auditionedKey: string | null;
  onAudition: (
    key: string,
    name: string,
    effects: EffectSpec[],
    acceptLabel: string,
  ) => void;
  onAccept: () => void;
  onCancel: () => void;
  onCandidateKeyDown: (
    event: KeyboardEvent,
    key: string,
    audition: () => void,
  ) => void;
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
              {(chain) => {
                const key = `chain:${chain.name}`;
                const audition = () =>
                  props.onAudition(key, chain.name, chain.chain, "Add chain");
                const removeChain = async () => {
                  if (await confirmAction({ title: `Remove the effect chain "${chain.name}"?`, message: "You can't undo this.", confirmLabel: "Remove" })) {
                    if (props.auditionedKey === key) props.onCancel();
                    props.onRemoveUserEffectChain(chain.name);
                  }
                };
                return (
                  <li
                    class="relative group/chain"
                    onContextMenu={(event) => openContextMenu(event, [
                      menuItem("Remove", removeChain, { danger: true }),
                    ])}
                  >
                    <button
                      class="toggle w-full flex items-center gap-2 px-3 pr-7 h-8 text-left cursor-grab active:cursor-grabbing"
                      data-browser-audition
                      aria-pressed={props.auditionedKey === key}
                      onClick={audition}
                      onDblClick={props.onAccept}
                      onKeyDown={(event) =>
                        props.onCandidateKeyDown(event, key, audition)
                      }
                      title={chain.description}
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
                      <UiIcon name="effects" size={17} class="shrink-0 text-(--color-accent-bright)/65" />
                      <span class="text-xs leading-tight truncate flex-1">{chain.name}</span>
                      <UiIcon name="grip" size={12} class="shrink-0 text-(--color-text-muted)/45 opacity-0 group-hover/chain:opacity-100" />
                    </button>
                    <button
                      class="absolute right-1 top-1 w-4 h-4 rounded text-[10px] text-(--color-text-muted) hover:text-(--color-danger) hover:bg-(--color-panel) opacity-0 group-hover/chain:opacity-100 focus-visible:opacity-100 focus-visible:outline-2 focus-visible:outline-(--color-accent-bright)"
                      aria-label={`Remove effect chain ${chain.name}`}
                      onClick={(event) => {
                        event.stopPropagation();
                        void removeChain();
                      }}
                      title="remove user chain"
                    >
                      <UiIcon name="close" size={12} />
                    </button>
                  </li>
                );
              }}
            </For>
          </ul>
        </section>
      </Show>
      <ul class="py-1">
        <For each={filteredEffects()}>
          {(effect) => {
            const key = `effect:${effect.kind}`;
            const candidate: EffectSpec = {
              kind: effect.kind,
              params: effect.params.map((param) => param.default),
            };
            const audition = () =>
              props.onAudition(key, effect.label, [candidate], "Add effect");
            return (
              <li class="group/effect">
                <button
                  class="toggle w-full flex items-center gap-2 px-3 h-8 text-left cursor-grab active:cursor-grabbing"
                  data-browser-audition
                  aria-pressed={props.auditionedKey === key}
                  onClick={audition}
                  onDblClick={props.onAccept}
                  onKeyDown={(event) =>
                    props.onCandidateKeyDown(event, key, audition)
                  }
                  title={effect.description}
                  draggable={true}
                  onDragStart={(event) =>
                    startDrag(event, EFFECT_MIME, effect.kind, effect.label)
                  }
                >
                  <UiIcon name="effects" size={17} class="shrink-0 text-(--color-accent-bright)/65" />
                  <span class="text-xs leading-tight truncate flex-1">{effect.label}</span>
                  <UiIcon name="grip" size={12} class="shrink-0 text-(--color-text-muted)/45 opacity-0 group-hover/effect:opacity-100" />
                </button>
              </li>
            );
          }}
        </For>
      </ul>
      <Show
        when={
          filteredEffects().length === 0 && filteredChains().length === 0
        }
      >
        <p class="px-4 py-3 text-xs text-(--color-text-muted)">
          No matches
        </p>
      </Show>
    </>
  );
}
