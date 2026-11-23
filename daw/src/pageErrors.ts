import { invoke } from "@tauri-apps/api/core";
import { showToast } from "./toasts";

/** The text logged for an error: its message, then its stack. */
export function describePageError(error: unknown): string {
  if (error instanceof Error) return error.stack?.includes(error.message) ? error.stack : `${error.message}\n${error.stack ?? ""}`;
  return String(error);
}

/** Writes every error the page does not catch to `page-errors.log` in the
 *  profile folder, and says so in a notice. An error thrown inside an update
 *  can leave part of the window stuck until a restart, and the log is how
 *  that is traced afterwards. */
export function logUncaughtPageErrors(target: Window = window): () => void {
  const report = (error: unknown) => {
    const text = describePageError(error);
    void invoke("log_page_error", { text }).catch(() => {});
    const first = text.split("\n")[0] ?? "";
    showToast(`Something went wrong: ${first}. It is written to page-errors.log.`, "error");
  };
  const onError = (event: ErrorEvent) => report(event.error ?? event.message);
  const onRejection = (event: PromiseRejectionEvent) => report(event.reason);
  target.addEventListener("error", onError);
  target.addEventListener("unhandledrejection", onRejection);
  return () => {
    target.removeEventListener("error", onError);
    target.removeEventListener("unhandledrejection", onRejection);
  };
}
