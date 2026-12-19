import { fileURLToPath } from "node:url";
import { defineConfig } from "vitest/config";

export default defineConfig({
  resolve: {
    // Handlers and tests copied from indexer/ import "envio"; it resolves to the shim.
    alias: { envio: fileURLToPath(new URL("./src/shim/envio.ts", import.meta.url)) },
  },
});
