// Lints the DAW's TypeScript the way clippy lints the engine: the type-aware
// TypeScript rules, and Solid's rules for reactivity, which catch mistakes
// TypeScript cannot see, such as reading a prop outside a tracked scope.
import js from "@eslint/js";
import solid from "eslint-plugin-solid/configs/typescript";
import globals from "globals";
import tseslint from "typescript-eslint";

export default tseslint.config(
  { ignores: ["dist", "src-tauri", "node_modules", "*.config.*"] },
  js.configs.recommended,
  ...tseslint.configs.recommendedTypeChecked,
  solid,
  {
    languageOptions: {
      globals: globals.browser,
      parserOptions: { projectService: true, tsconfigRootDir: import.meta.dirname },
    },
  },
  {
    rules: {
      // The rule already knows that `addEventListener` and `setTimeout` call
      // their callback later, outside any tracking scope, so a read there is
      // the value at that time. These app helpers do the same with every
      // function they are given. None of them calls one while a component
      // renders or sets up, so listing them hides no stale read.
      "solid/reactivity": ["warn", {
        customReactiveFunctions: [
          // contextMenu.ts: they store `onSelect` in the menu row, and the menu calls it on a click.
          "menuItem",
          "menuSwatches",
          "menuButtons",
          // mixControlMenu.ts, trackDuckMenu.ts: they build menu rows that call `onChange`,
          // `onAutomate` and `onPick` when a row is chosen or a typed value is entered.
          "mixControlMenu",
          "duckTriggerItems",
          // escapeDismiss.ts: `close` runs on an Escape press; `isOpen` runs inside the helper's own createEffect.
          "closeOnEscape",
          // asHandler.ts: returns a wrapper that calls the function when the wrapper is called, as a handler.
          "asHandler",
          // pictureDrag.ts: `grab` runs on pointerdown and `move` on pointermove.
          "pictureDrag",
          // @tauri-apps/api/event: the callback runs on each event the engine sends.
          "listen",
          // A browser global, like setTimeout: the callback runs in a later microtask.
          "queueMicrotask",
          // App.tsx startUp: registers the function with onCleanup, so it runs when App unmounts.
          "onUnmount",
          // Pointer drags: the callbacks run on pointermove and pointerup. These are local
          // helpers in VocalEditor.tsx, PatchCanvas.tsx and TrackMixControls.tsx, named for
          // what they do so that no unrelated function shares the name.
          "followBlockPointer",
          "trackPointerDrag",
          "followPointerDrag",
          // PhraseCanvas props: App keeps the function and calls it from its own drop handlers.
          "onRegisterCanvasPointResolver",
          "onRegisterInstrumentDrop",
        ],
      }],
    },
  },
);
