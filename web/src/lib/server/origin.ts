/**
 * The site's own origins (https://host[:port]), as a viewer's browser sees them: what a passkey
 * assertion is checked against, and the address this request was sent to.
 *
 * `request.url` cannot be used for this: the standalone server (web/Dockerfile) builds it from the
 * address it listens on, http://0.0.0.0:3000, whatever host the browser asked for. The Host header has
 * the real one, or X-Forwarded-Host behind a proxy that rewrites Host.
 *
 * A caller can write any host here, and gains nothing by it: the browser binds an assertion to the
 * page's host (the RP id the authenticator signs), so one made on another site for its own host is by
 * another passkey than the wallet's signer.
 */
export function siteOrigins(request: Request, siteUrl = process.env.NEXT_PUBLIC_SITE_URL): string[] {
  const first = (name: string) => request.headers.get(name)?.split(",")[0]?.trim() || undefined;
  const origins = new Set<string>();
  const add = (url: string | undefined) => {
    if (!url) return;
    try {
      const { origin, protocol } = new URL(url);
      if (protocol === "https:" || protocol === "http:") origins.add(origin);
    } catch {
      // not a URL: ignore it
    }
  };
  const forwarded = first("x-forwarded-proto");
  for (const host of [first("x-forwarded-host"), first("host")]) {
    if (!host) continue;
    // browsers only offer passkeys on https, or on http for localhost
    const local = /^(localhost|[^/@]+\.localhost)(:\d+)?$/i.test(host);
    add(`${local ? (forwarded === "https" ? "https" : "http") : "https"}://${host}`);
  }
  if (origins.size === 0) add(request.url);
  add(siteUrl);
  return [...origins];
}
