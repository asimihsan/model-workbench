import eslint from "@eslint/js";
import tseslint from "typescript-eslint";

export default tseslint.config(
  { ignores: [".build/**", "cdk.tf.json"] },
  eslint.configs.recommended,
  {
    files: ["**/*.ts"],
    extends: [tseslint.configs.strictTypeChecked, tseslint.configs.stylisticTypeChecked],
    languageOptions: { parserOptions: { projectService: true } },
  },
  {
    files: ["viewer-request.js"],
    languageOptions: { sourceType: "module", globals: { handler: "readonly" } },
    rules: { "no-unused-vars": ["error", { varsIgnorePattern: "^handler$" }] },
  },
);
