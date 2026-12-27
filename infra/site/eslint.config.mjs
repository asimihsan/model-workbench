import eslint from "@eslint/js";
import tseslint from "typescript-eslint";
import { defineConfig } from "eslint/config";

export default defineConfig(
  { ignores: [".build/**", "cdk.tf.json"] },
  eslint.configs.recommended,
  {
    files: ["**/*.ts"],
    extends: [tseslint.configs.strictTypeChecked, tseslint.configs.stylisticTypeChecked],
    languageOptions: { parserOptions: { projectService: true } },
  },
  {
    files: ["viewer-request.js"],
    languageOptions: { ecmaVersion: 2017, sourceType: "module", globals: { handler: "readonly" } },
    rules: { "no-unused-vars": ["error", { varsIgnorePattern: "^handler$", caughtErrorsIgnorePattern: "^_" }] },
  },
);
