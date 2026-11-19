import { createSignal } from "solid-js";

export interface ChoiceOption<T extends string = string> {
  value: T;
  label: string;
  description?: string;
  primary?: boolean;
}

export interface ChoiceRequest<T extends string = string> {
  kind?: "choice";
  title: string;
  message?: string;
  options: readonly ChoiceOption<T>[];
  cancelLabel?: string;
}

export interface TextEntryRequest {
  kind?: "text";
  title: string;
  message?: string;
  label: string;
  value?: string;
  multiline?: boolean;
  /** Show copyable text without allowing edits. */
  readOnly?: boolean;
  placeholder?: string;
  submitLabel?: string;
  cancelLabel?: string;
  /** Return an error message to block submission, or null when valid. */
  validate?: (value: string) => string | null;
}

export interface NumberEntryRequest extends Omit<TextEntryRequest, "kind" | "value" | "multiline" | "validate"> {
  kind?: "number";
  value?: number;
  min?: number;
  max?: number;
  step?: number;
  validate?: (value: number) => string | null;
}

export interface ConfirmRequest {
  kind?: "confirm";
  title: string;
  message?: string;
  /** The action word on the button: "Remove", "Delete", "Discard". */
  confirmLabel: string;
  cancelLabel?: string;
}

export type DialogRequest = ChoiceRequest | TextEntryRequest | NumberEntryRequest | ConfirmRequest;

export interface OpenDialog {
  request: DialogRequest;
  settle: (value: string | number | null) => void;
}

const [activeChoice, setActiveChoice] = createSignal<OpenDialog | null>(null);

/** The active app-level choice. Render one ChoiceDialogHost near the app root. */
export const choiceDialog = activeChoice;

/** Ask for one explicit option. Escape, the backdrop, and Cancel resolve null. */
export function choose<T extends string>(request: ChoiceRequest<T>): Promise<T | null> {
  if (request.options.length < 2) {
    throw new Error("A choice dialog requires at least two options");
  }
  // A caller should not strand an older promise if two workflows overlap.
  activeChoice()?.settle(null);
  return new Promise<T | null>((resolve) => {
    setActiveChoice({
      request: { ...request, kind: "choice" },
      settle: (value) => resolve(value as T | null),
    });
  });
}

/** Ask before a destructive action. Only the action button resolves true. */
export function confirmAction(request: ConfirmRequest): Promise<boolean> {
  activeChoice()?.settle(null);
  return new Promise((resolve) => setActiveChoice({
    request: { ...request, kind: "confirm" },
    settle: (value) => resolve(value === "confirm"),
  }));
}

/** Request text without blocking the browser UI. Empty strings are valid unless validation rejects them. */
export function enterText(request: TextEntryRequest): Promise<string | null> {
  activeChoice()?.settle(null);
  return new Promise((resolve) => setActiveChoice({
    request: { ...request, kind: "text" },
    settle: (value) => resolve(value as string | null),
  }));
}

/** Request a finite number, with optional bounds and caller validation. */
export function enterNumber(request: NumberEntryRequest): Promise<number | null> {
  activeChoice()?.settle(null);
  return new Promise((resolve) => setActiveChoice({
    request: { ...request, kind: "number" },
    settle: (value) => resolve(value as number | null),
  }));
}

export function closeChoiceDialog(value: string | number | null = null): void {
  const current = activeChoice();
  if (!current) return;
  setActiveChoice(null);
  current.settle(value);
}
