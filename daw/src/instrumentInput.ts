import { isKit } from "./kit";
import { pluginInstrumentPresets } from "./plugins";
import { INSTRUMENT_PRESETS, loadUserPresets } from "./presets";
import type { InstrumentDefinition } from "./types";

/** A new instrument definition for `expression`. Without a `name`, it takes
 *  the name of the user, plugin or built-in preset with that exact sound. */
export function instrumentInput(expression: string, name?: string): Omit<InstrumentDefinition, "id"> {
  const preset = name ? undefined
    : [...loadUserPresets(), ...pluginInstrumentPresets(), ...INSTRUMENT_PRESETS].find((item) => item.expression === expression);
  return {
    expression,
    name: name ?? preset?.name ?? "Custom sound",
    kind: expression.trimStart().startsWith("drum_kit(") || isKit(expression) ? "drums" : "melodic",
  };
}
