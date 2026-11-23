/** The element of a one-element list, or `undefined` for any other length.
 *  For labels like "Delete track Bass" that only apply to exactly one item. */
export function single<T>(items: readonly T[]): T | undefined {
  return items.length === 1 ? items[0] : undefined;
}
