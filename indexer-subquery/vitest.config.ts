import { fileURLToPath } from "node:url";
import { defineConfig } from "vitest/config";

export default defineConfig({
  resolve: {
    // The reference run in test/sandbox.test.ts uses indexer-stellar as it is, with its own shim.
    alias: { envio: fileURLToPath(new URL("../indexer-stellar/src/shim/envio.ts", import.meta.url)) },
  },
  test: { testTimeout: 60_000 },
});
