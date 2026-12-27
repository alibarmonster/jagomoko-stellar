// Prepended to dist/index.js by scripts/build.mjs, so it runs before any bundled module loads.
// SubQuery runs mappings in a vm2 NodeVM, whose global object has no TextEncoder/TextDecoder (the
// Stellar SDK creates both while loading). The host's classes from the allowed `util` builtin do not
// work as they are: the host TextDecoder rejects a Uint8Array made inside the sandbox (another realm),
// and a host TextEncoder hands back host Uint8Arrays, which fail `instanceof Uint8Array` checks here.
// So bytes are copied across in both directions.
(function () {
  var hostUtil = require("util");
  var HostBuffer = require("buffer").Buffer;
  function toSandboxBytes(host) {
    var out = new Uint8Array(host.length);
    for (var i = 0; i < host.length; i++) out[i] = host[i];
    return out;
  }
  function SandboxTextDecoder(label, options) {
    this._decoder = new hostUtil.TextDecoder(label, options);
    this.encoding = this._decoder.encoding;
    this.fatal = this._decoder.fatal;
    this.ignoreBOM = this._decoder.ignoreBOM;
  }
  SandboxTextDecoder.prototype.decode = function (input, options) {
    if (input === undefined || input === null) return this._decoder.decode(undefined, options);
    var view = ArrayBuffer.isView(input)
      ? new Uint8Array(input.buffer, input.byteOffset, input.byteLength)
      : new Uint8Array(input);
    var copy = HostBuffer.alloc(view.length);
    for (var i = 0; i < view.length; i++) copy[i] = view[i];
    return this._decoder.decode(copy, options);
  };
  function SandboxTextEncoder() {
    this._encoder = new hostUtil.TextEncoder();
    this.encoding = "utf-8";
  }
  SandboxTextEncoder.prototype.encode = function (input) {
    return toSandboxBytes(this._encoder.encode(input === undefined ? "" : String(input)));
  };
  SandboxTextEncoder.prototype.encodeInto = function (input, dest) {
    var bytes = this.encode(input);
    var n = Math.min(bytes.length, dest.length);
    for (var i = 0; i < n; i++) dest[i] = bytes[i];
    return { read: n === bytes.length ? String(input).length : undefined, written: n };
  };
  if (typeof globalThis.TextDecoder !== "function") globalThis.TextDecoder = SandboxTextDecoder;
  if (typeof globalThis.TextEncoder !== "function") globalThis.TextEncoder = SandboxTextEncoder;
})();
