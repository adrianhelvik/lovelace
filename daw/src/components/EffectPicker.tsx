import { For, Show, createEffect, createSignal, type JSX } from "solid-js";
import { effectSearchHint, rankEffects } from "../effectSearch";
import { effectCatalog, loadFxFavorites, loadFxRecent, pushFxRecent, toggleFxFavorite, type EffectDef, type UserEffectChain } from "../effects";

/** The list of effect kinds to choose from, with a filter field. Favourites
 *  come first, then the recently added kinds, then the catalog by category.
 *  A typed filter keeps the catalog order. Enter takes the highlighted row,
 *  and the arrow keys move the highlight. The effect rack and the patch
 *  canvas both use it. */
export default function EffectPicker(props: {
  /** The heading, such as "Add an effect". */
  title: string;
  onPick: (kind: string) => void;
  /** Classes for the outer panel, which sets its size and place. */
  class?: string;
  /** Chains saved with "Save as chain…". They show first, under "Saved
   *  chains", and a typed filter finds them by name. */
  chains?: readonly UserEffectChain[];
  onPickChain?: (chain: UserEffectChain) => void;
}): JSX.Element {
  const [query, setQuery] = createSignal("");
  const [highlight, setHighlight] = createSignal(0);
  const [favorites, setFavorites] = createSignal<ReadonlySet<string>>(loadFxFavorites());
  const [recent, setRecent] = createSignal<ReadonlyArray<string>>(loadFxRecent());

  const filtered = () => {
    const catalog = effectCatalog();
    const q = query().trim().toLowerCase();
    if (q === "") {
      const favs = favorites();
      const recentKinds = recent().filter((k) => !favs.has(k));
      const recentDefs = recentKinds
        .map((k) => catalog.find((d) => d.kind === k))
        .filter((d): d is EffectDef => d != null);
      const recentSet = new Set(recentKinds);
      return [
        ...catalog.filter((def) => favs.has(def.kind)),
        ...recentDefs,
        ...catalog.filter((def) => !favs.has(def.kind) && !recentSet.has(def.kind)),
      ];
    }
    return rankEffects(q, catalog);
  };

  const chains = () => {
    if (!props.onPickChain) return [];
    const q = query().trim().toLowerCase();
    return (props.chains ?? []).filter((chain) => q === "" || chain.name.toLowerCase().includes(q) || chain.description.toLowerCase().includes(q));
  };

  /** The rows: the flat list with section headers when no filter is typed.
   *  `flatIdx` points back into the flat list, so the headers do not move
   *  the keyboard highlight. */
  type Row = { header: string } | { def: EffectDef; flatIdx: number };
  const rows = (): Row[] => {
    const list = filtered();
    if (query().trim() !== "") return list.map((def, i) => ({ def, flatIdx: i }));
    const favs = favorites();
    const recentSet = new Set(recent().filter((k) => !favs.has(k)));
    const out: Row[] = [];
    let lastHeader: string | null = null;
    list.forEach((def, i) => {
      const header = favs.has(def.kind)
        ? "★ Favorites"
        : recentSet.has(def.kind)
          ? "Recent"
          : (def.category ?? (def.isPlugin ? "Plugins" : "Other"));
      if (header !== lastHeader) {
        out.push({ header });
        lastHeader = header;
      }
      out.push({ def, flatIdx: i });
    });
    return out;
  };

  // A new query makes its first match the next Enter target.
  createEffect(() => {
    query();
    setHighlight(0);
  });

  function pick(kind: string) {
    setRecent((cur) => pushFxRecent(cur, kind));
    props.onPick(kind);
  }

  return (
    <div class={`flex flex-col bg-(--color-surface) border border-(--color-border-strong) rounded shadow-2xl overflow-hidden ${props.class ?? ""}`}>
      <div class="px-3 py-2 border-b border-(--color-border) text-[11px] uppercase tracking-wider text-(--color-text-muted) shrink-0 flex items-center gap-2">
        <span>{props.title}</span>
        <Show when={query().trim() !== ""}>
          <span
            class="text-(--color-text-dim) normal-case tracking-normal text-[10px]"
            title={`${filtered().length} match${filtered().length === 1 ? "" : "es"} of ${effectCatalog().length}`}
          >
            {filtered().length}/{effectCatalog().length}
          </span>
        </Show>
        <input
          type="text"
          value={query()}
          placeholder="Filter…"
          aria-label="Filter effects"
          autofocus
          ref={(element) => queueMicrotask(() => { if (element.isConnected) element.focus({ preventScroll: true }); })}
          onInput={(e) => setQuery(e.currentTarget.value)}
          onKeyDown={(e) => {
            const list = filtered();
            if (e.key === "Enter") {
              const target = list[highlight()] ?? list[0];
              const chain = chains()[0];
              if (target) {
                e.preventDefault();
                pick(target.kind);
              } else if (chain) {
                e.preventDefault();
                props.onPickChain!(chain);
              }
            } else if (e.key === "ArrowDown") {
              e.preventDefault();
              if (list.length > 0) setHighlight((i) => Math.min(list.length - 1, i + 1));
            } else if (e.key === "ArrowUp") {
              e.preventDefault();
              if (list.length > 0) setHighlight((i) => Math.max(0, i - 1));
            }
          }}
          class="ml-auto bg-(--color-bg) border border-(--color-border) rounded px-2 py-0.5 text-[11px] normal-case tracking-normal w-32 focus:outline-none focus:border-(--color-accent)"
        />
      </div>
      <div class="flex-1 overflow-y-auto">
        <Show when={effectSearchHint(query())}>
          {(hint) => <p class="px-3 py-2 border-b border-(--color-border) text-[11px] leading-snug text-(--color-text-dim)" role="note">{hint()}</p>}
        </Show>
        <Show when={chains().length > 0}>
          <div class="px-3 pt-2 pb-1 text-[10px] uppercase tracking-widest text-(--color-text-muted) bg-(--color-bg)/60 border-b border-(--color-border) sticky top-0">
            Saved chains
          </div>
          <For each={chains()}>
            {(chain) => (
              <button class="w-full text-left px-3 py-2 border-b border-(--color-border) flex items-center gap-2 hover:bg-(--color-panel-hi)"
                aria-label={`Add the chain ${chain.name}`} onClick={() => props.onPickChain!(chain)}>
                <span class="w-4 shrink-0 text-center text-(--color-text-muted)" aria-hidden="true">⛓</span>
                <div class="flex-1 min-w-0">
                  <div class="text-sm font-semibold">{chain.name}</div>
                  <div class="truncate text-[11px] text-(--color-text-dim)">{chain.description}</div>
                </div>
              </button>
            )}
          </For>
        </Show>
        <For
          each={rows()}
          fallback={chains().length > 0 ? undefined : (
            <div class="px-3 py-6 text-center text-[12px] text-(--color-text-muted)">
              No effects match "{query()}".
            </div>
          )}
        >
          {(row) => {
            if ("header" in row) {
              return (
                <div class="px-3 pt-2 pb-1 text-[10px] uppercase tracking-widest text-(--color-text-muted) bg-(--color-bg)/60 border-b border-(--color-border) sticky top-0">
                  {row.header}
                </div>
              );
            }
            const { def, flatIdx } = row;
            let button: HTMLButtonElement | undefined;
            // The arrow keys can push the highlight out of view. Hover also
            // moves it, but the row is in view then and nothing scrolls.
            createEffect(() => {
              if (flatIdx === highlight() && button) button.scrollIntoView({ block: "nearest" });
            });
            const isFav = () => favorites().has(def.kind);
            return (
              <button
                ref={(el) => (button = el)}
                class="w-full text-left px-3 py-2 border-b border-(--color-border) last:border-b-0 flex items-center gap-2"
                classList={{
                  "bg-(--color-accent)/15": flatIdx === highlight(),
                  "hover:bg-(--color-panel-hi)": flatIdx !== highlight(),
                }}
                onMouseEnter={() => setHighlight(flatIdx)}
                onClick={() => pick(def.kind)}
              >
                <span
                  role="button"
                  tabindex={-1}
                  aria-label={`Favourite ${def.label}`}
                  aria-pressed={isFav()}
                  class="toggle shrink-0 rounded text-[14px] leading-none w-4 text-center cursor-pointer"
                  title={isFav() ? "unstar — remove from favorites" : "star — pin to the top of the picker"}
                  onClick={(e) => {
                    e.stopPropagation();
                    setFavorites((cur) => toggleFxFavorite(cur, def.kind));
                  }}
                >
                  {isFav() ? "★" : "☆"}
                </span>
                <div class="flex-1 min-w-0">
                  <div class="text-sm font-semibold flex items-center gap-1.5">
                    {def.label}
                    <Show when={def.isPlugin}>
                      <span class="px-1 py-px rounded text-[10px] uppercase tracking-wider bg-(--color-accent)/20 text-(--color-accent-bright) border border-(--color-accent)/40">
                        plugin
                      </span>
                    </Show>
                  </div>
                  <div class="text-[11px] text-(--color-text-dim)">{def.description}</div>
                </div>
              </button>
            );
          }}
        </For>
      </div>
    </div>
  );
}
