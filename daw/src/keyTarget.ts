const TEXT_INPUT_TYPES = new Set(["", "text", "search", "email", "url", "tel", "password", "number"]);

/** True where typing edits text: a text input, a textarea or editable content. */
export function isTextEntry(element: Element | EventTarget | null): boolean {
  if (!(element instanceof HTMLElement)) return false;
  if (element instanceof HTMLTextAreaElement) return true;
  if (element instanceof HTMLInputElement) return TEXT_INPUT_TYPES.has(element.getAttribute("type")?.toLowerCase() ?? "");
  return element.isContentEditable || element.closest("[contenteditable]:not([contenteditable='false'])") != null;
}

/** True when `key`, pressed on `target`, belongs to that field rather than to
 *  the app's shortcuts. A text field keeps every key, because it has its own
 *  typing to undo. Another input, such as a slider, keeps its own keys. Space
 *  and the keys with Cmd or Ctrl go to the app, so Space plays and Cmd+Z
 *  undoes after a slider was moved. */
export function keyBelongsToField(key: string, target: EventTarget | null, modifiers: { command?: boolean } = {}): boolean {
  if (isTextEntry(target)) return true;
  return target instanceof HTMLInputElement && key !== " " && !modifiers.command;
}
