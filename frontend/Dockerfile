# Build
FROM oven/bun:1.5.0-slim AS build
WORKDIR /app

COPY package.json bun.lock ./
RUN bun install --frozen-lockfile

COPY . .
RUN bun run --bun build

# Production dependencies
FROM oven/bun:1.5.0-slim AS prod-deps
WORKDIR /app

COPY package.json bun.lock ./
RUN bun install --production --frozen-lockfile --ignore-scripts --omit=peer

# Runtime
FROM oven/bun:1.5.0-slim AS runtime
WORKDIR /app

ENV NODE_ENV=production \
    HOST=0.0.0.0 \
    PORT=4000

COPY package.json ./
COPY --from=prod-deps /app/node_modules ./node_modules

EXPOSE 4000

HEALTHCHECK --interval=5s --timeout=5s --start-period=10s --retries=10 \
  CMD ["bun", "-e", "fetch('http://127.0.0.1:'+(process.env.PORT||4000)+'/healthz').then(r=>process.exit(r.ok?0:1)).catch(()=>process.exit(1))"]

COPY --from=build /app/build ./build

USER bun:bun

CMD ["bun", "./build"]
