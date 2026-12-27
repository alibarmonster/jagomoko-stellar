// node scripts/build.mjs: bundles src/index.ts (and the indexer-stellar decoder and handlers it
// imports) into dist/index.js, a single CommonJS file for SubQuery's sandbox. The sandbox only lets a
// mapping require a few Node builtins, so everything else is bundled, and modules that read files
// are swapped for bundle-friendly stand-ins.
import { build } from "esbuild";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const here = (p) => fileURLToPath(new URL(p, import.meta.url));
const SANDBOX_BUILTINS = ["assert", "buffer", "crypto", "util", "path", "url", "stream"];

/** indexer-stellar/src/deployment.ts reads deployment.json with fs: use src/deployment.ts instead. */
const deploymentStandIn = {
  name: "deployment-stand-in",
  setup(b) {
    b.onResolve({ filter: /\/deployment\.js$/ }, (args) =>
      args.importer.includes("/indexer-stellar/src/") ? { path: here("../src/deployment.ts") } : undefined,
    );
  },
};

// TextEncoder/TextDecoder for the sandbox (see the file), set before any bundled code runs.
const BANNER = readFileSync(here("./sandbox-banner.js"), "utf8");

const result = await build({
  entryPoints: [here("../src/index.ts")],
  outfile: here("../dist/index.js"),
  bundle: true,
  platform: "node",
  format: "cjs",
  target: "node18",
  sourcemap: "inline",
  banner: { js: BANNER },
  // One copy of the Stellar SDK, and only its base (XDR, strkeys, scVal): the indexer-stellar sources
  // would otherwise pull in their own copy, and the full SDK brings HTTP clients the sandbox lacks.
  alias: { envio: here("../src/envio.ts"), "@stellar/stellar-sdk": here("../node_modules/@stellar/stellar-sdk/lib/esm/base/index.js") },
  inject: [here("../src/buffer-shim.ts")],
  external: SANDBOX_BUILTINS,
  plugins: [deploymentStandIn],
  metafile: true,
  logLevel: "warning",
});

// Fail the build if anything outside the sandbox's allowed builtins is still required at runtime.
const allowed = new Set(SANDBOX_BUILTINS);
const imports = new Set();
for (const out of Object.values(result.metafile.outputs)) for (const i of out.imports) if (i.external) imports.add(i.path);
const bad = [...imports].filter((p) => !allowed.has(p.replace(/^node:/, "")));
if (bad.length) {
  console.error(`dist/index.js requires modules the SubQuery sandbox does not allow: ${bad.join(", ")}`);
  process.exit(1);
}
const bytes = Object.values(result.metafile.outputs)[0].bytes;
console.log(`build: dist/index.js ${(bytes / 1024).toFixed(0)} KiB, requires ${[...imports].join(", ") || "nothing"}`);
