import { onCleanup } from "solid-js";

/** Removes a subscription when the current Solid owner is disposed, for
 *  example when the app unmounts. Call it while the owner is current, before
 *  any await. A registration that finishes after the dispose is removed as
 *  soon as it arrives. A registration that fails goes to `failed`. */
export function removeOnCleanup(registration: Promise<() => void>, failed: (error: unknown) => void = () => {}): void {
  let disposed = false;
  let remove: (() => void) | undefined;
  onCleanup(() => {
    disposed = true;
    remove?.();
    remove = undefined;
  });
  registration.then((unsubscribe) => {
    if (disposed) unsubscribe();
    else remove = unsubscribe;
  }, failed);
}
