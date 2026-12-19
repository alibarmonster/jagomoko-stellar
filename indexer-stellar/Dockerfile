# The indexer worker: creates the tables, tracks them in Hasura, loads snapshot/snapshot.sql.gz into an
# empty database, then polls Stellar RPC for the jagomoko contracts' events (src/main.ts).
# Built by the root docker-compose.yml; the build context is this folder.
FROM oven/bun:1.4.4-slim

WORKDIR /app
ENV NODE_ENV=production

COPY package.json bun.lock ./
RUN bun install --frozen-lockfile --production

# tsconfig.json carries the "envio" -> src/shim/envio.ts path the handlers import
COPY tsconfig.json schema.graphql deployment.json ./
COPY src ./src
COPY snapshot ./snapshot

USER bun
CMD ["bun", "src/main.ts"]
