// Injected by scripts/build.mjs wherever the bundle uses `Buffer`. The sandbox's global Buffer is the
// host's, behind vm2's proxy, so the byte arrays it returns come from another realm, and
// @exodus/bytes (the Stellar SDK's base32/strkey code) then rejects valid keys. The npm `buffer`
// package lives inside the sandbox realm. @exodus/bytes reads `globalThis.Buffer` by destructuring,
// which no bundler rewrite reaches, so the global is replaced too (this module always initialises
// before the code that uses it).
import { Buffer } from "../node_modules/buffer/index.js";

(globalThis as { Buffer?: unknown }).Buffer = Buffer;

export { Buffer };
