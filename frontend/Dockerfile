# ---- build stage ----
FROM oven/bun:1.5.0-slim AS build
WORKDIR /app

COPY package.json bun.lock ./
RUN bun install --frozen-lockfile

COPY . .
RUN bun run --bun build

# ---- runtime stage ----
FROM oven/bun:1.5.0-slim
WORKDIR /app

COPY --from=build /app/build ./build
COPY package.json bun.lock ./
RUN bun install --production --frozen-lockfile --ignore-scripts

ENV NODE_ENV=production

# Documentation only; the actual listen port is configurable via PORT
# (set to 4000 in docker-compose.yml).
EXPOSE 4000

CMD ["bun", "./build"]
