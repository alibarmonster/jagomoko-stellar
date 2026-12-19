# The jagomoko web app (Next.js), production build. Built by the root docker-compose.yml; the build
# context is this folder. Node 22.18+ is required by smart-account-kit and the Channels client.
FROM node:22.23.5-bookworm-slim AS build
COPY --from=oven/bun:1.4.4-slim /usr/local/bin/bun /usr/local/bin/bun

WORKDIR /app
ENV NEXT_TELEMETRY_DISABLED=1 \
    NEXT_OUTPUT=standalone

COPY package.json bun.lock ./
RUN bun install --frozen-lockfile

COPY . .

# NEXT_PUBLIC_* values are inlined into the browser bundle at build time, so they are build args.
# None of them is a secret (CHANNELS_API_KEY is read only at run time, on the server).
ARG NEXT_PUBLIC_SAMPLE_DATA=false
ARG NEXT_PUBLIC_CHAIN_MODE=true
ARG NEXT_PUBLIC_STELLAR_RPC_URL=https://soroban-testnet.stellar.org
ARG NEXT_PUBLIC_REPO_URL=https://github.com/alibarmonster/jagomoko-stellar
ARG NEXT_PUBLIC_SITE_URL=
# Also set during the build so pages that read the indexer are rendered per request instead of
# being frozen at build time (nothing is fetched from it during the build).
ARG INDEXER_GRAPHQL_URL=http://hasura:8080/v1/graphql
ENV NEXT_PUBLIC_SAMPLE_DATA=$NEXT_PUBLIC_SAMPLE_DATA \
    NEXT_PUBLIC_CHAIN_MODE=$NEXT_PUBLIC_CHAIN_MODE \
    NEXT_PUBLIC_STELLAR_RPC_URL=$NEXT_PUBLIC_STELLAR_RPC_URL \
    NEXT_PUBLIC_REPO_URL=$NEXT_PUBLIC_REPO_URL \
    NEXT_PUBLIC_SITE_URL=$NEXT_PUBLIC_SITE_URL \
    INDEXER_GRAPHQL_URL=$INDEXER_GRAPHQL_URL

RUN bun run build

FROM node:22.23.5-bookworm-slim
WORKDIR /app
ENV NODE_ENV=production \
    NEXT_TELEMETRY_DISABLED=1 \
    PORT=3000 \
    HOSTNAME=0.0.0.0

# the standalone server (only the traced node_modules), plus the static assets it serves
COPY --from=build --chown=node:node /app/.next/standalone ./
COPY --from=build --chown=node:node /app/.next/static ./.next/static
COPY --from=build --chown=node:node /app/public ./public
# character names live in .data/profiles.json when no Upstash Redis is configured
RUN mkdir -p /app/.data && chown node:node /app/.data

USER node
EXPOSE 3000
CMD ["node", "server.js"]
