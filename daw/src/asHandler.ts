/** Adapts an async function to the `void`-returning callback an event
 *  handler, menu item or button expects, without leaving the promise
 *  "misused". The promise is deliberately not awaited: nothing in the UI can
 *  wait on a click. A rejection is not swallowed. It becomes an unhandled
 *  rejection, which `logUncaughtPageErrors` writes to `page-errors.log` and
 *  shows in a notice. A handler that can fail in a way the person should be
 *  told about in its own words still catches and reports that itself. */
export function asHandler<Args extends unknown[]>(
  run: (...args: Args) => Promise<unknown>,
): (...args: Args) => void {
  return (...args) => {
    void run(...args);
  };
}
