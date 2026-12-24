# Docker & Compose Review — Images, Build Contexts, and Stack

**Date:** 2026-12-24
**Scope:** `backend/Dockerfile`, `backend/docker-entrypoint.sh`, `backend/.dockerignore`, `frontend/Dockerfile`, `frontend/.dockerignore`, `docker-compose.yml`, and the CI/deploy scripts that build or consume them.
**Status:** Open findings H1–H2, M2, M4–M5, L1–L2, L4. M1 resolved 2026-12-24. M3 partially resolved 2026-12-24 (non-root users done; Compose hardening remains). L3 partially resolved 2026-12-24 (prod-deps stage added; image slimming remains).

Related reviews: [`config-secrets-review.md`](./config-secrets-review.md), [`ci-pipeline-review.md`](./ci-pipeline-review.md), [`ci-build-stage-review.md`](./ci-build-stage-review.md), [`ci-cd-plan.md`](./ci-cd-plan.md).

---

## Verification performed

| Check | Result |
| --- | --- |
| Static inspection | Read both Dockerfiles, both `.dockerignore` files, `backend/docker-entrypoint.sh`, `docker-compose.yml`, `.env.example`, `.gitlab-ci.yml`, `ci/build-image.sh`, `ci/e2e.sh`, `deploy/*.sh`, `backend/src/{main,config,bin/seed,bin/seed_gre}.rs`, `frontend/src/{hooks.server.ts,env.ts}`, README and related reviews. |
| `docker compose config` with root `.env` | Renders cleanly; DB volume maps to `/var/lib/postgresql` (correct for the Postgres 18 layout). |
| `docker compose --env-file /dev/null config -q` with only the variables defined in CI jobs | Fails interpolation: `BACKEND_IMAGE`, `FRONTEND_IMAGE`, `FRONTEND_HOST`, `FRONTEND_PORT`, and `BACKEND_URL` are missing. |
| Local image inspection (`oobleck-backend:local`, `oobleck-frontend:local`) | Both run as `uid=0`. Frontend image has no `wget`/`curl`; its base image defines a `bun` user (uid 1000) that the Dockerfile does not use. Backend binaries total ~25 MB; frontend `node_modules` is ~59 MB. Image sizes: backend ~188 MB, frontend ~449 MB (base `oven/bun:1.5.0-slim` is ~376 MB). |
| Adapter-bun output | `frontend/build/server/adapter-index.js` reads `HOST`/`PORT`, defaults `PORT` to `3000` when unset, and sets up SIGTERM/SIGINT graceful shutdown with `SHUTDOWN_TIMEOUT=30`. |
| Entrypoint/seed logic | `docker-entrypoint.sh` uses `set -e` and `exec oobleck-backend`. `seed` and `seed_gre` both check existing quiz titles, so the entrypoint is idempotent. `seed_gre` embeds `data/gregmat_words.json` at compile time via `include_str!`, so runtime does not need `data/`. |
| Not run | No full stack rebuild/run and no end-to-end test execution. Findings are from static review, Compose interpolation checks, and inspection of locally built images. |

Working tree note: `backend/.dockerignore` and `frontend/.dockerignore` were modified (uncommitted at review time) to exclude `.env*`; this review reflects the working tree.

---

## What is already good

- **Multi-stage images with minimal runtime copies.** Backend runtime copies only the three binaries and entrypoint; no source, `Cargo.toml`, migrations, or `.env` files reach it. Frontend runtime copies only `build/` plus production dependencies. Runtime Debian matches the build stage (`trixie`) for glibc compatibility.
- **Build-context hygiene is mostly right.** Backend uses selective `COPY`; frontend excludes `node_modules/`, `build/`, `.svelte-kit/`, coverage, and `.env*` (working tree). Frontend build pins `bun install --frozen-lockfile` and uses `--bun`; runtime uses `--production --frozen-lockfile --ignore-scripts`.
- **Bun version is consistent** between Dockerfile (`oven/bun:1.5.0-slim`), `packageManager` in `package.json` (`bun@1.5.0`), and `.gitlab-ci.yml`.
- **Backend compile-time input handling is deliberate.** The `touch src/main.rs src/bin/*.rs` workaround addresses `sqlx::migrate!`/`include_str!` dependency tracking; comments explain why.
- **Compose fails fast on missing values** via `${VAR:?}` for secrets and deployment coordinates; no secrets are hardcoded. DB and backend publish no host ports; frontend binding requires an explicit `FRONTEND_HOST`/`FRONTEND_PORT` (default in template is `127.0.0.1`).
- **Startup ordering is explicit:** `db` healthcheck → `backend` → `frontend` via `depends_on: condition: service_healthy`; all services use `restart: unless-stopped`.
- **Postgres 18 volume path is correct:** mounting `/var/lib/postgresql` matches the 18+ image's `18/docker` layout (documented in README).
- **Deploy uses immutable image tags** (`:$CI_COMMIT_SHA`), pulls before `up`, and pre-deploy backups/rollback remain in place.

---

## Findings

### H1. E2E stage still targets port 80 and a `wget` binary that the Bun image does not have

**Locations:** `.gitlab-ci.yml:263` (`--variable host=http://frontend`), `.gitlab-ci.yml:292` (`PLAYWRIGHT_BASE_URL=http://frontend`), `ci/e2e.sh:48-52`, `docker-compose.yml:39-47`, `frontend/Dockerfile:12-25`. Regression introduced by `5f40248` (nginx on port 80 → adapter-bun on port 4000).

**Problem:**

- Compose sets the frontend container to `PORT=4000`; adapter-bun listens on 4000. Both e2e jobs use `http://frontend` with no port, so they connect to port 80 and fail.
- `ci/e2e.sh` probes `http://127.0.0.1/` both with the wrong port and with `wget` inside the frontend container. `oven/bun:1.5.0-slim` ships neither `wget` nor `curl` (verified in the built image), so the script fails at `wget: not found` even aside from the port mismatch.
- This was missed because the migration commit updated local defaults (`localhost:4000`) but not Compose-network URLs or the e2e probe.

**Impact:** `e2e:api`, `e2e:browser`, and the Compose stack readiness check in `ci/e2e.sh` cannot succeed against the current stack; e2e/deploy are blocked.

**Fix:**

- Update both CI references to `http://frontend:4000`.
- Replace the `wget` probe in `ci/e2e.sh` with a Bun-based fetch (or remove it once Compose waits on a frontend healthcheck):

```sh
docker compose exec -T frontend bun -e \
  "fetch('http://127.0.0.1:'+(process.env.PORT||4000)+'/').then(r=>process.exit(r.ok?0:1)).catch(()=>process.exit(1))"
```

- Add a frontend healthcheck (see M1) and let `docker compose up -d --wait` cover readiness; keep `/api/health` for end-to-end verification in deploy/tests.

---

### H2. Compose-required variables are missing from the CI jobs that use Compose

**Locations:** `docker-compose.yml:19,37,40,45-46`; `.gitlab-ci.yml:91-100` (`validate:compose`), `.gitlab-ci.yml:234-248` (`.e2e`); `ci/e2e.sh:42-43`.

**Problem:** `docker-compose.yml` marks `BACKEND_IMAGE`, `FRONTEND_IMAGE`, `FRONTEND_HOST`, `FRONTEND_PORT`, and `BACKEND_URL` as required via `${VAR:?}`. In a clean CI checkout there is no root `.env`, and the job definitions supply only PostgreSQL/JWT variables. `ci/e2e.sh` exports the two image variables, but not the other three. Running `docker compose --env-file /dev/null config -q` with only the job variables fails on all five variables.

**Impact:** `validate:compose` and e2e jobs fail before tests unless undocumented GitLab project-level variables happen to supply the values. The pipeline depends on external configuration not visible in the repository or review docs.

**Fix:** Add explicit job variables for all Compose-based jobs, keeping production fail-fast behavior intact:

```yaml
BACKEND_IMAGE: oobleck-backend:ci
FRONTEND_IMAGE: oobleck-frontend:ci
FRONTEND_HOST: 127.0.0.1
FRONTEND_PORT: "4000"
BACKEND_URL: http://backend:3000
```

`ci/e2e.sh` may still override the image variables with registry/SHA references. Document these CI variables alongside the deploy variables in README/CI docs.

---

### M1. ~~Frontend image is not self-contained: default port disagrees with `EXPOSE`, and there is no frontend healthcheck~~ — Resolved (2026-12-24)

**Locations:** `frontend/Dockerfile:12-25`, `docker-compose.yml:39-47`, generated `frontend/build/server/adapter-index.js`.

**Problem:**

- `EXPOSE 4000` is documentation only. With no `PORT` env (e.g., `docker run -p 4000:4000 oobleck-frontend:local`), adapter-bun falls back to port `3000`, so the container never answers on the exposed port. Only Compose sets `PORT: 4000`.
- The frontend service has no `healthcheck`, so `docker compose up -d --wait` and `depends_on` do not wait for it. `ci/e2e.sh` tries to compensate with the broken probe in H1; `deploy.sh` compensates with a post-up curl loop.

**Impact:** Images behave differently standalone vs. Compose; operators/debugging tools get misleading port expectations; Compose readiness checks stop at backend health.

**Fix:**

- Set defaults in the runtime stage so the image matches `EXPOSE`:

```dockerfile
ENV NODE_ENV=production \
    HOST=0.0.0.0 \
    PORT=4000
```

- Add a frontend healthcheck using Bun's built-in fetch (no curl/wget needed), probing `/` or `/api/health` if the proxy path should be included:

```yaml
healthcheck:
  test: ["CMD", "bun", "-e", "fetch('http://127.0.0.1:'+(process.env.PORT||4000)+'/').then(r=>process.exit(r.ok?0:1)).catch(()=>process.exit(1))"]
  interval: 5s
  timeout: 3s
  retries: 10
  start_period: 5s
```

Compose can keep explicit `HOST`/`PORT` values or rely on the image defaults.

**Resolution (2026-12-24):** `frontend/Dockerfile` now sets `ENV NODE_ENV=production HOST=0.0.0.0 PORT=4000` and defines a Bun-based `HEALTHCHECK` probing a dedicated `/healthz` route (`frontend/src/routes/healthz/+server.ts`, `200 ok`, `no-store`; `process.env.PORT || 4000` so port overrides still work). Verified by building the image and running it standalone without environment overrides: it listened on port 4000, served `/` and `/healthz` with HTTP 200, and reached `healthy` after ~6s. Compose inherits both the port defaults and the image healthcheck, so `docker compose up -d --wait` now waits for the frontend as well; the redundant `HOST`/`PORT` overrides were removed from `docker-compose.yml`. H1's e2e URL/probe fixes are still required.

---

### M2. Backend dependency cache is mostly ineffective in CI, and `cargo build` is not locked

**Locations:** `backend/Dockerfile:5-20`, `ci/build-image.sh:75-91`, `.gitlab-ci.yml:178-205`.

**Problem:**

- The comment says "Cache the dependency build: copy manifests first, then sources", but `COPY src`, `migrations`, and `data` happen before any `cargo fetch`/build. The single `RUN cargo build` layer therefore changes whenever any source changes, invalidating its layer key.
- Cache mounts (`/usr/local/cargo/registry`, `/app/target`) are not exported by BuildKit `--cache-to type=registry` (only image layers are). Each CI job creates a fresh `docker-container` builder (`ci/build-image.sh`), so the mount starts empty and every release build recompiles all Rust dependencies. Local repeated builds benefit; CI barely does.
- `cargo build --release --bins` does not pass `--locked`; Cargo may update `Cargo.lock` during a build instead of failing if manifests and lockfile diverge.

**Impact:** Long release build times and avoidable CI load; lockfile drift across builds is possible.

**Fix:**

- Add `--locked` to the Cargo invocation.
- Separate dependency compilation from application sources, e.g. with `cargo-chef` (`chef prepare` / `chef cook --release --locked`) or a dummy-source dependency layer, then copy real sources and rebuild. Ensure the dependency build lands in a layer covered by registry cache (or use `sccache` with a persistent backend) rather than relying only on a cache mount.
- Keep the `touch`/migration note; alternatively add a `build.rs` with `cargo:rerun-if-changed=migrations`/`data` so Cargo tracks these inputs itself.

---

### M3. Both runtime images run as root; Compose has no container hardening — Partially resolved (2026-12-24)

**Locations:** `backend/Dockerfile:23-39`, `frontend/Dockerfile:12-25`, `docker-compose.yml` services.

**Problem:** Neither Dockerfile switches users. Verified `id` in both local images is `uid=0(root)`. The Bun base image already provides `bun` (uid 1000), but `/app` and its contents are root-owned. Backend root was previously noted as an accepted trade-off in [`config-secrets-review.md`](./config-secrets-review.md) (L5); the frontend now adds a second root process. Compose sets no `cap_drop`, `security_opt`, or read-only filesystem options.

**Impact:** Unnecessary privilege and writable app files if either service is compromised; larger blast radius on the host.

**Fix:**

- Backend: create/use an unprivileged user (or `USER 10001:10001`) and `COPY --chown=...` the binaries/entrypoint; verify seeding and startup need no writable paths.
- Frontend: `RUN chown -R bun:bun /app` and add `USER bun`; verify Bun runs with read-only app files (base image disables the transpiler cache via `BUN_RUNTIME_TRANSPILER_CACHE_PATH=0`).
- Compose hardening for `backend`/`frontend` (not `db`, which uses the image's own postgres-user entrypoint):

```yaml
cap_drop: [ALL]
security_opt: ["no-new-privileges:true"]
```

Consider `read_only: true` with a small `/tmp` tmpfs after testing. This is defense-in-depth; the root finding itself is the main fix.

**Partial resolution (2026-12-24):** Non-root users are implemented in both images:

- `backend/Dockerfile` creates a dedicated `app` user/group `10001:10001` and ends with `USER 10001:10001`; binaries remain root-owned but read/execute-only for the app user. Verified `id` reports `uid=10001(app) gid=10001(app)` and the API binary runs as that user (fails only on missing `DATABASE_URL` when launched without env).
- `frontend/Dockerfile` uses the base image's `bun:bun` (`1000:1000`), copies app files and production `node_modules` as root-owned read-only files, and installs production deps in the separate `prod-deps` stage (cached on `package.json`/`bun.lock` alone), copying `build/` last. Verified standalone container runs as `uid=1000(bun) gid=1000(bun)`, reaches `healthy`, serves `/` with HTTP 200, and `/app` is non-writable.

Still open: Compose `cap_drop`, `security_opt: ["no-new-privileges:true"]`, and optional `read_only`/tmpfs hardening.

---

### M4. Mutable base-image tags and unpinned Postgres make builds non-reproducible

**Locations:** `backend/Dockerfile:2,23` (`rust:1-slim-trixie`, `debian:trixie-slim`), `frontend/Dockerfile:2,12` (`oven/bun:1.5.0-slim`), `docker-compose.yml:3` (`postgres:18-alpine`), `.gitlab-ci.yml` Postgres service images, `ci/build-image.sh:75` (`--pull`).

**Problem:** All base images are referenced by mutable tags. `docker buildx build --pull` always fetches the current tag contents, so a rebuild can silently change the Rust toolchain, Debian libraries, Bun runtime, or Postgres patch level. The same `postgres:18-alpine` tag is used in CI tests/e2e and local environments, so database behavior can drift between runs. Even pinned tags leave apt packages (`curl`, `ca-certificates`) floating unless versions or snapshots are pinned.

**Impact:** Non-reproducible images and CI results; unexpected behavior after a base image update; no digest record of what shipped.

**Fix:**

- Pin base images by digest (`FROM rust:1-slim-trixie@sha256:...`) and update deliberately via Renovate/Dependabot Docker digest updates. Keep the human-readable tag alongside the digest.
- Centralize the Postgres image reference (shared YAML anchor or CI variable) so compose, backend tests, and e2e use the same digest.
- Record image digests/SBOM per release if provenance is needed; the Bun patch tag and version alignment are already a good start.

---

### M5. Compose healthchecks can be premature, fragile to interpolation, and do not check DB readiness

**Locations:** `docker-compose.yml:11-16` (db), `:29-34` (backend); `backend/src/routes/mod.rs:12-15` (`/api/health`); `backend/src/main.rs` (`0.0.0.0:{port}`).

**Problem:**

- **DB healthcheck:** `pg_isready -U ... -d ...` without `-h` connects over the Unix socket. The official Postgres 18 entrypoint runs a temporary server on the socket during `initdb` before the final server listens on TCP, so the healthcheck can report healthy during initialization. Compose also interpolates `${POSTGRES_USER}`/`${POSTGRES_DB}` at render time and inserts them unquoted into the shell command.
- **Backend healthcheck:** `curl http://localhost:3000/api/health` uses `localhost`, which resolves to both `::1` and `127.0.0.1` in the Debian container while Axum binds only IPv4 `0.0.0.0`. Curl usually falls back, but `127.0.0.1` is deterministic. Port `3000` is also hardcoded while `PORT` is not passed through Compose (tracked separately as M7 in [`config-secrets-review.md`](./config-secrets-review.md)).
- **Endpoint scope:** `/api/health` returns static `{"status":"ok"}` without touching the DB. After startup, Compose and deploy's `/api/health` check cannot detect a lost DB connection.

**Impact:** A starting backend can race a temp Postgres instance or fail on IPv6-first resolution; a backend that cannot reach the database can still appear healthy to Compose/deploy probes.

**Fix:**

```yaml
# db
test: ["CMD-SHELL", "pg_isready -h 127.0.0.1 -U \"$${POSTGRES_USER}\" -d \"$${POSTGRES_DB}\""]

# backend
test: ["CMD-SHELL", "curl -fsS http://127.0.0.1:3000/api/health || exit 1"]
```

Using `$${...}` makes Compose pass literal `$` so the container environment is evaluated at runtime (works because the db service already has those env vars). If `PORT` is made configurable, pass it into the service and probe `127.0.0.1:$${PORT}`. Consider adding a cheap `SELECT 1` readiness check to `/api/health` (or a separate `/api/ready`) if deploy/monitoring should detect DB loss.

---

### L1. Compose lacks log rotation, resource limits, and network segmentation

**Locations:** `docker-compose.yml` (no `logging`, `mem_limit`/`cpus`, or explicit `networks`).

**Problem:** Default `json-file` logs can grow without bound and fill the VPS disk. There are no CPU/memory/PID limits, so a runaway backend/Bun process or heavy query can starve Postgres and the host. All three services share the default network, allowing the frontend container to reach `db:5432`.

**Fix:**

- Add a shared logging anchor with `max-size`/`max-file` (or configure the Docker daemon log driver).
- Set conservative `mem_limit`/`cpus`/`pids_limit` (or `deploy.resources.limits`) sized for the VPS.
- Split networks so only backend talks to db:

```yaml
networks:
  edge:
  data:
    internal: true

db:       networks: [data]
backend:  networks: [data, edge]
frontend: networks: [edge]
```

---

### L2. Graceful shutdown gaps vs. Compose stop timeout

**Locations:** `backend/src/main.rs:62` (`axum::serve` without `with_graceful_shutdown`), `docker-compose.yml` (no `stop_grace_period`), generated frontend adapter (`SHUTDOWN_TIMEOUT=30` default).

**Problem:** On `docker stop`/recreate, Compose sends SIGTERM then SIGKILL after 10 seconds by default. The backend has no SIGTERM handler, so in-flight requests are dropped immediately. The frontend adapter waits up to 30 seconds to drain, longer than the default 10-second stop timeout, so it can be SIGKILLed mid-drain. No data corruption is expected (DB operations are transactional), but deploy/restart causes avoidable failed requests.

**Fix:** Implement `axum::serve(...).with_graceful_shutdown(...)` for SIGTERM/CTRL_C; set `stop_grace_period` (e.g., 15–30s) for frontend/backend in Compose or lower the frontend's `SHUTDOWN_TIMEOUT` to fit under the stop timeout. Entrypoint `exec` already keeps the API as PID 1, which is good.

---

### L3. Frontend runtime image is large and reinstalls dependencies at runtime-image build time — Partially resolved (2026-12-24)

**Locations:** `frontend/Dockerfile:12-17`; inspected images.

**Problem:** The frontend image is ~449 MB: `oven/bun:1.5.0-slim` alone is ~376 MB, production `node_modules` adds ~59 MB, and `build/` is ~2.7 MB. The runtime stage runs `bun install --production`, requiring registry access while building the runtime image. It is currently needed because the built server chunk imports `jspdf` as a bare specifier (`build/server/chunks/pdf.js`), so simply deleting the install would break `/app/build/server`.

**Fix (optional):**

- Bundle the server output with Bun (e.g., `bun build --target bun`) or an adapter-bun bundling option so the runtime needs no `node_modules` and no `bun install`; alternatively copy production `node_modules` from a controlled build stage.
- Evaluate a smaller Bun runtime base (alpine/distroless variant, if published for the pinned version) with matching healthcheck tooling.
- Backend runtime installs `ca-certificates` + `curl` (~26 MB apt layer) solely for the healthcheck; acceptable, but a static healthcheck helper or distroless-style image could slim it if image size becomes important. Keep `curl`/`HOME` tradeoffs in mind before changing.

**Partial resolution (2026-12-24):** Added a dedicated `prod-deps` stage running `bun install --production --frozen-lockfile --ignore-scripts --omit=peer`; the runtime stage copies `/app/node_modules` from it (root-owned, read-only to `bun`) and no longer runs an install in the final stage. Verified build, standalone healthcheck (`healthy`), non-root runtime, `/` HTTP 200, production-only modules (no `vite`, `jspdf` present). Image size is ~447 MB vs ~449 MB before, so the remaining win is bundling the server or using a smaller Bun runtime base.

---

### L4. Minor context/doc observations

- The uncommitted `.dockerignore` changes correctly exclude `.env*`. `frontend/.dockerignore` re-includes `!.env.example`, and the frontend Dockerfile's `COPY . .` still copies that template into the build stage. It contains no secrets, but excluding it (and `README.md`/`Dockerfile`/test configs) would keep the build context minimal. Backend's `.dockerignore` lists both `.env*` and `.env.*` (redundant, harmless).
- README Dev Notes still says `cargo run --bin seed` "will duplicate quizzes if run repeatedly"; current `seed.rs` skips existing titles and the entrypoint comment correctly calls seeding idempotent. Update the README so operators don't unnecessarily truncate data.
- The entrypoint runs `sqlx::migrate!` three times per start (inside `seed`, `seed_gre`, then the API). Migration checks are idempotent and fast, but consolidating migrations into one step (or having seeds assume schema is ready) would simplify startup if it grows.
- When committing the `.dockerignore` updates, update stale references in `docs/config-secrets-review.md` (M3 / L5 line references) so the cross-review notes stay accurate.

---

## Open items already tracked in `config-secrets-review.md`

These affect Docker Compose but are not re-counted as new findings here:

| Existing ID | Issue | Compose touchpoint |
| --- | --- | --- |
| H2 | Raw `DATABASE_URL` interpolation breaks on URL-special characters in `POSTGRES_PASSWORD` (e.g. `/`, `@`, `:`) | `docker-compose.yml:22` |
| M1 | Placeholder/weak secret validation gaps (`JWT_SECRET`, `POSTGRES_PASSWORD`) | `.env.example`, backend startup, compose fail-fast only checks non-empty |
| M2 | `CORS_ORIGINS` not passed through Compose; dev defaults apply in production | `docker-compose.yml:21-24` |
| M7 | `PORT` not passed into backend container; 3000 hardcoded in healthcheck/BACKEND_URL | `docker-compose.yml:21-38` |
| M5 / M8 / L5 | Deploy `.env` handling/backups, auth token/rate-limit gaps, env-based secret visibility/root | `deploy/deploy.sh`, Compose env, Dockerfile |

---

## Priority summary

| Priority | Item | Summary |
| --- | --- | --- |
| High | H1 | Fix e2e URLs (`frontend:4000`) and remove `wget` probe; add frontend healthcheck |
| High | H2 | Define required Compose variables in CI jobs (`validate:compose`, e2e) |
| ~~Medium~~ | ~~M1~~ | Resolved 2026-12-24: image default port matches `EXPOSE`; Bun-based frontend `HEALTHCHECK` added |
| Medium | M2 | Split Rust dependency build for CI cache; add `cargo build --locked` |
| Partial | M3 | Non-root users done 2026-12-24; Compose `cap_drop`/`no-new-privileges`/optional read-only remain |
| Medium | M4 | Pin base images (including Postgres shared across Compose/CI) by digest |
| Medium | M5 | Harden DB/backend healthchecks (TCP, runtime env, `127.0.0.1`); consider DB-aware readiness |
| Low | L1 | Add log rotation, resource limits, and network separation |
| Low | L2 | Add backend graceful shutdown and align `stop_grace_period`/frontend shutdown timeout |
| Partial | L3 | Prod-deps stage added and runtime install removed 2026-12-24; optional bundling/smaller Bun base remain |
| Low | L4 | Tighten ignore/context details and sync README/review notes |

**Suggested order:**

1. Unblock CI: fix H1 (port/tool) and H2 (compose CI variables); M1's frontend healthcheck is done.
2. Fix build reproducibility/performance: M2 (`--locked`, CI cache layer) and M4 (digest pinning).
3. Harden runtime: remaining M3 Compose flags (`cap_drop`, `no-new-privileges`, test read-only), M5 (healthchecks), and the deploy-relevant existing H2 (DATABASE_URL encoding) / M7 (PORT).
4. Address operational hardening (L1, L2) and remaining image slimming (L3: bundling/smaller base); clean up docs/context notes (L4).
