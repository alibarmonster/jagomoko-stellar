import type { NextConfig } from "next";

const securityHeaders = [
  { key: "X-Content-Type-Options", value: "nosniff" },
  { key: "X-Frame-Options", value: "DENY" },
  { key: "Referrer-Policy", value: "strict-origin-when-cross-origin" },
  { key: "Permissions-Policy", value: "camera=(), microphone=(), geolocation=(), payment=()" },
];

const config: NextConfig = {
  // the Docker image (web/Dockerfile) ships the self-contained server only; other hosts keep the default
  ...(process.env.NEXT_OUTPUT === "standalone" ? { output: "standalone" as const } : {}),
  reactStrictMode: true,
  poweredByHeader: false,
  // the floating "N" of `next dev` would otherwise show up in the OBS browser source
  devIndicators: false,
  async headers() {
    // A strict Content-Security-Policy is added together with the data layer
    // (it has to list the indexer, RPC and auth origins).
    return [{ source: "/:path*", headers: securityHeaders }];
  },
};

export default config;
