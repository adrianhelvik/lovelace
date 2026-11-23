/** The modal dialog on top, or null when none is open. A modal dialog is a
 *  box over a dimmed page, such as the macro dialog or the export dialog. */
export function topModalDialog(doc: Document = document): HTMLElement | null {
  const open = doc.querySelectorAll<HTMLElement>('[role="dialog"][aria-modal="true"], [role="alertdialog"][aria-modal="true"]');
  return open.length > 0 ? open[open.length - 1]! : null;
}

/** True while a modal dialog is open. The app's own shortcuts then do
 *  nothing, and only the dialog's keys work: Escape, Enter, Tab and typing. */
export function modalDialogOpen(doc: Document = document): boolean {
  return topModalDialog(doc) != null;
}

const FIELD = 'input:not([type="hidden"]):not([disabled]), select:not([disabled]), textarea:not([disabled])';
const FOCUSABLE = `${FIELD}, button:not([disabled]), [href], [tabindex]:not([tabindex="-1"])`;

/** Put the focus on the first field of each modal dialog that opens, or on
 *  its first button when it has no field. A dialog that already moved the
 *  focus inside itself keeps it there. Returns a function that stops it. */
export function focusOpeningDialogs(doc: Document = document): () => void {
  const seen = new WeakSet<Element>();
  const focusInside = (dialog: HTMLElement) => {
    if (seen.has(dialog)) return;
    seen.add(dialog);
    queueMicrotask(() => {
      if (!dialog.isConnected || dialog.contains(doc.activeElement)) return;
      const first = dialog.querySelector<HTMLElement>(FIELD) ?? dialog.querySelector<HTMLElement>(FOCUSABLE);
      (first ?? dialog).focus({ preventScroll: true });
    });
  };
  const observer = new MutationObserver(() => {
    doc.querySelectorAll<HTMLElement>('[role="dialog"][aria-modal="true"], [role="alertdialog"][aria-modal="true"]').forEach(focusInside);
  });
  observer.observe(doc.body, { childList: true, subtree: true });
  return () => observer.disconnect();
}
