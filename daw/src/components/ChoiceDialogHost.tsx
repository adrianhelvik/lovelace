import { For, Match, Show, Switch, createEffect, createMemo, createSignal, onCleanup, type JSX } from "solid-js";
import { Portal } from "solid-js/web";
import { choiceDialog, closeChoiceDialog, type ChoiceRequest, type ConfirmRequest, type NumberEntryRequest, type TextEntryRequest } from "../choiceDialog";

/** App-level host for explicit choices, confirmations and non-blocking text/number entry. */
export default function ChoiceDialogHost(): JSX.Element {
  let panel: HTMLDivElement | undefined;
  const [draft, setDraft] = createSignal("");
  const request = () => choiceDialog()?.request;
  const entry = () => {
    const value = request();
    return value?.kind === "text" || value?.kind === "number" ? value : undefined;
  };
  const error = createMemo(() => {
    const value = entry();
    if (!value) return null;
    if (value.kind === "number") {
      const number = Number(draft());
      if (!draft().trim() || !Number.isFinite(number)) return "Enter a valid number.";
      if (value.min != null && number < value.min) return `Enter ${value.min} or more.`;
      if (value.max != null && number > value.max) return `Enter ${value.max} or less.`;
      return value.validate?.(number) ?? null;
    }
    return (value as TextEntryRequest).validate?.(draft()) ?? null;
  });
  /** True once the person typed or tried to submit. An error waits until
   *  then, so an empty field does not open red. */
  const [touched, setTouched] = createSignal(false);
  const shownError = () => (touched() ? error() : null);
  const submitEntry = () => {
    const value = entry();
    setTouched(true);
    if (!value || error()) return;
    closeChoiceDialog(value.kind === "number" ? Number(draft()) : draft());
  };

  onCleanup(() => closeChoiceDialog());
  createEffect(() => {
    const active = choiceDialog();
    if (!active) return;
    const current = active.request;
    setDraft(current.kind === "number" ? String(current.value ?? "") : current.kind === "text" ? current.value ?? "" : "");
    setTouched(false);
    const previous = document.activeElement as HTMLElement | null;
    const id = window.setTimeout(() => {
      // A confirmation guards a destructive action, so Cancel takes focus and
      // a stray Enter keeps the work.
      const control = panel?.querySelector<HTMLElement>(current.kind === "confirm" ? "[data-cancel]" : current.kind === "choice" ? "[data-primary], button" : "input, textarea");
      control?.focus();
      if (control instanceof HTMLInputElement || control instanceof HTMLTextAreaElement) control.select();
    });
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault(); event.stopImmediatePropagation(); closeChoiceDialog(); return;
      }
      if (event.key !== "Tab" || !panel) return;
      const controls = [...panel.querySelectorAll<HTMLElement>("input:not(:disabled), textarea:not(:disabled), button:not(:disabled), [tabindex]:not([tabindex='-1'])")];
      if (!controls.length) return;
      const first = controls[0]!, last = controls[controls.length - 1]!;
      if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last.focus(); }
      else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first.focus(); }
    };
    window.addEventListener("keydown", onKeyDown, true);
    onCleanup(() => {
      window.clearTimeout(id); window.removeEventListener("keydown", onKeyDown, true);
      if (previous?.isConnected) previous.focus({ preventScroll: true });
    });
  });

  const inputClass = "mt-1 w-full rounded-md border border-(--color-border-strong) bg-(--color-panel) px-2.5 py-2 text-sm text-(--color-text) outline-none focus:border-(--color-accent)";
  const entryForm = (value: TextEntryRequest | NumberEntryRequest) => <form class="mt-4" onSubmit={(event) => { event.preventDefault(); submitEntry(); }}>
    <label for="choice-dialog-entry" class="text-[11px] font-medium text-(--color-text-muted)">{value.label}</label>
    <Show when={value.kind === "text" && value.multiline} fallback={<input id="choice-dialog-entry" class={inputClass}
      type={value.kind === "number" ? "number" : "text"} value={draft()} placeholder={value.placeholder}
      min={value.kind === "number" ? value.min : undefined} max={value.kind === "number" ? value.max : undefined}
      step={value.kind === "number" ? value.step ?? "any" : undefined} aria-invalid={!!shownError()} aria-describedby={shownError() ? "choice-dialog-error" : undefined}
      readOnly={value.kind === "text" && value.readOnly}
      onInput={(event) => { setDraft(event.currentTarget.value); setTouched(true); }}
      onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); submitEntry(); } }} />}>
      <textarea id="choice-dialog-entry" class={`${inputClass} min-h-24 resize-y`} value={draft()} placeholder={value.placeholder}
        aria-invalid={!!shownError()} aria-describedby={shownError() ? "choice-dialog-error" : undefined}
        readOnly={value.kind === "text" && value.readOnly} onInput={(event) => { setDraft(event.currentTarget.value); setTouched(true); }}
        onKeyDown={(event) => { if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) { event.preventDefault(); submitEntry(); } }} />
    </Show>
    <Show when={shownError()}><p id="choice-dialog-error" role="alert" class="mt-1.5 text-[11px] text-(--color-danger)">{shownError()}</p></Show>
    <div class="mt-4 flex justify-end gap-2 border-t border-(--color-border) pt-3">
      <button type="button" class="rounded-md px-3 py-1.5 text-xs text-(--color-text-muted) hover:bg-(--color-hover)" onClick={() => closeChoiceDialog()}>{value.cancelLabel ?? "Cancel"}</button>
      <button type="submit" data-primary disabled={!!shownError()} class="rounded-md bg-(--color-accent)/20 px-3 py-1.5 text-xs font-medium text-(--color-accent-bright) disabled:opacity-40">{value.submitLabel ?? "OK"}</button>
    </div>
  </form>;

  return <Show when={choiceDialog()}>{(open) => <Portal>
    <div class="fixed inset-0 z-[120] flex items-start justify-center bg-(--color-scrim) px-4 pb-4 pt-[min(16vh,130px)] backdrop-blur-[2px]"
      onPointerDown={(event) => { if (event.target === event.currentTarget) closeChoiceDialog(); }} onKeyDown={(event) => event.stopPropagation()}>
      <div ref={panel} role="dialog" aria-modal="true" aria-labelledby="choice-dialog-title" class="w-full max-w-md rounded-xl border border-(--color-border-strong) bg-(--color-surface) p-4 shadow-2xl shadow-black/50">
        <h2 id="choice-dialog-title" class="text-sm font-semibold text-(--color-text)">{open().request.title}</h2>
        <Show when={open().request.message}><p class="mt-1 text-xs leading-5 text-(--color-text-muted)">{open().request.message}</p></Show>
        <Switch>
          <Match when={open().request.kind === "choice"}>
            <div class="mt-4 grid gap-2"><For each={(open().request as ChoiceRequest).options}>{(option) => <button type="button"
              data-primary={option.primary ? "true" : undefined} class={`rounded-lg border px-3 py-2 text-left ${option.primary ? "border-(--color-accent)/60 bg-(--color-accent)/15" : "border-(--color-border) bg-(--color-panel)"}`}
              onClick={() => closeChoiceDialog(option.value)}><span class="block text-xs font-medium">{option.label}</span><Show when={option.description}><span class="mt-0.5 block text-[11px] text-(--color-text-muted)">{option.description}</span></Show></button>}</For></div>
            <div class="mt-3 flex justify-end border-t border-(--color-border) pt-3"><button type="button" class="rounded-md px-3 py-1.5 text-xs text-(--color-text-muted) hover:bg-(--color-hover)" onClick={() => closeChoiceDialog()}>{open().request.cancelLabel ?? "Cancel"}</button></div>
          </Match>
          <Match when={open().request.kind === "confirm"}>
            <div class="mt-4 flex justify-end gap-2 border-t border-(--color-border) pt-3">
              <button type="button" data-cancel class="rounded-md px-3 py-1.5 text-xs text-(--color-text-muted) hover:bg-(--color-hover) focus-visible:outline focus-visible:outline-2 focus-visible:outline-(--color-accent)" onClick={() => closeChoiceDialog()}>{open().request.cancelLabel ?? "Cancel"}</button>
              <button type="button" data-primary class="rounded-md bg-(--color-danger-tint) px-3 py-1.5 text-xs font-medium text-(--color-danger) hover:bg-(--color-danger-tint)" onClick={() => closeChoiceDialog("confirm")}>{(open().request as ConfirmRequest).confirmLabel}</button>
            </div>
          </Match>
          <Match when={entry()}>{(value) => entryForm(value())}</Match>
        </Switch>
      </div>
    </div>
  </Portal>}</Show>;
}
