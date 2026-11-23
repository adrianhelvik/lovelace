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
);
