# Configuration & Secrets Handling Review — Oobleck

**Date:** 2026-12-19
**Scope:** Runtime config loading and validation, `.env` templates and local files, Docker/Compose secrets, image build contexts, deploy/rollback scripts, GitLab CI credentials, and credential/token handling.
**Status:** Open findings below. The current tracked tree contains no real secrets (only `.env.example` templates), but several operational and hardening issues remain. Secret values are intentionally not reproduced in this document.

Related documents: [`Review.md`](./Review.md), [`Review-2026-11-21.md`](./Review-2026-11-21.md), [`ci-build-stage-review.md`](./ci-build-stage-review.md), [`ci-cd-plan.md`](./ci-cd-plan.md).

---

## Verification performed

| Check | Result |
| --- | --- |
| `git ls-files '*env*'` | Only `.env.example`, `backend/.env.example`, and `frontend/src/vite-env.d.ts` are tracked. No real `.env` file is tracked on any branch. |
| `git check-ignore -v` | `.env` is ignored by the root `.gitignore`; `backend/.env`, `frontend/.env`, build output, and IDE files are ignored by the split `backend/.gitignore` / `frontend/.gitignore` / root `.gitignore`. |
| `git log --all -S <local DB password>` | The DB password currently used by local `.env` / `backend/.env` appears in commits `d0bb7b5`–`772ee83` (hardcoded in `README.md` and `docker-compose.yml`, removed in `772ee83`). |
| `git log --all -S <local JWT secret>` | The current local JWT secret does **not** appear in git history. |
| `git log --all -p` secret-pattern scan | No live tokens or private keys found; only the example placeholder `github_pat_...` in `.env.example` and docs. |
| `docker compose config` with a `/`-containing password | Rendered `DATABASE_URL: postgres://u:a/b@db:5432/d` — no URL-encoding is applied. |
| URL authority parsing check with `/` in password | The `/` ends the authority; host/path parse incorrectly, so the connection URL is malformed. |
| Static inspection | All config/secret touchpoints read: `.env*`, `docker-compose.yml`, both Dockerfiles and `.dockerignore`s, `deploy/*.sh`, `ci/*.sh`, `.gitlab-ci.yml`, `backend/src/{config,main,auth}.rs`, `backend/src/routes/auth.rs`, `backend/src/bin/seed*.rs`, `frontend/src/lib/{api.ts,auth.svelte.ts}`, `frontend/src/{hooks.server.ts,env.ts}`, `frontend/vite.config.ts`, tests, README, and existing reviews. |

No application or container runtime tests were run for this review (static review plus the checks above).

---

## 1. How configuration and secrets flow today

### Local backend development

```text
backend/.env (gitignored, mode 0664 on reviewed machine)
   │  dotenvy::dotenv().ok()  (backend/src/main.rs:16, seed binaries)
   ▼
std::env -> Config::from_env()  (backend/src/config.rs:95-126)
   ├─ DATABASE_URL   required
   ├─ JWT_SECRET     required, byte length >= 32
   ├─ PORT           optional, default 3000
   └─ CORS_ORIGINS   optional, default localhost:5173 + 127.0.0.1:5173
   ▼
AppState { db: PgPool, jwt_secret: String }
   ├─ JWT sign / verify (HS256, 7-day exp in backend/src/auth.rs:22)
   └─ AuthUser extractor clones jwt_secret per request (auth.rs:56)

RUST_LOG is read by tracing-subscriber directly (backends default when unset:
oobleck_backend=debug,tower_http=info).
```

`seed` and `seed_gre` only read `DATABASE_URL` (and load `backend/.env` via `dotenvy`).

### Docker Compose stack

```text
repo root .env (gitignored, auto-loaded by Compose)
   ├─ POSTGRES_USER / POSTGRES_PASSWORD / POSTGRES_DB ──► db service env
   ├─ POSTGRES_* + JWT_SECRET ──► backend service env
   │     DATABASE_URL is composed in YAML:
   │     postgres://${POSTGRES_USER}:${POSTGRES_PASSWORD}@db:5432/${POSTGRES_DB}
   ├─ RUST_LOG ──► backend env (optional, info default)
   ├─ BACKEND_URL ──► frontend env (required; frontend listens on HOST=0.0.0.0:4000)
   ├─ FRONTEND_HOST / FRONTEND_PORT ──► frontend published address (required)
   └─ REGISTRY_IMAGE / GHCR_USER / GHCR_TOKEN / optional deploy vars
         consumed by deploy/deploy.sh (not by the containers)

Images:
  backend/Dockerfile  selective COPY only (src, migrations, data, Cargo.*) — no .env
  frontend/Dockerfile COPY . . then bun run --bun build — relies on frontend/.dockerignore
  frontend Bun server proxies /api -> BACKEND_URL (http://backend:3000 locally; same origin, no CORS)
```

The backend container does not read a `.env` file at runtime; Compose injects
variables through `environment:`. `CORS_ORIGINS` and `PORT` are **not** passed
through Compose.

### CI / CD (GitLab → VPS)

```text
GitLab CI variables (external, protected/masked as configured in GitLab UI)
   ├─ REGISTRY_HOST / REGISTRY_IMAGE_PREFIX  (defined in .gitlab-ci.yml)
   ├─ REGISTRY_USERNAME / REGISTRY_PASSWORD  (build + verify-images)
   ├─ REGISTRY_USER     / REGISTRY_PASSWORD  (e2e — different user variable name)
   ├─ SSH_PRIVATE_KEY (File var), SSH_KNOWN_HOSTS
   ├─ STAGING_DEPLOY_USER/HOST/PATH, PROD_DEPLOY_USER/HOST/PATH
   └─ STAGING_HEALTH_URL / PROD_HEALTH_URL (fallback URLs are placeholder domains)

deploy job -> ssh VPS:
   cd $DEPLOY_PATH && IMAGE_TAG=$CI_COMMIT_SHA ./deploy/deploy.sh
     ├─ sources VPS .env with set -a (all vars exported)
     ├─ optional: printf %s "$GHCR_TOKEN" | docker login ghcr.io -u "$GHCR_USER" --password-stdin
     ├─ pg_dump backup -> backups/pre-<tag>-<timestamp>.sql.gz
     ├─ docker compose pull backend frontend
     └─ docker compose up -d --wait --wait-timeout 180
```

---

## 2. Configuration and secret inventory

### 2.1 Variables

| Variable | Consumed by | Required / default | Secret? | Location / notes |
| --- | --- | --- | --- | --- |
| `DATABASE_URL` | backend, `seed`, `seed_gre` | Required | **Yes** (contains DB password) | `backend/.env` locally; composed in `docker-compose.yml:22` for Docker |
| `JWT_SECRET` | backend | Required, `>= 32` bytes | **Yes** | `backend/.env` / root `.env`; Compose requires it via `${JWT_SECRET:?}` (`docker-compose.yml:23`) |
| `POSTGRES_USER` | Compose `db`, `deploy.sh` (`pg_dump`) | Required (Compose `${...:?}`) | No | Root `.env` |
| `POSTGRES_PASSWORD` | Compose `db`, embedded in `DATABASE_URL` | Required (Compose `${...:?}`) | **Yes** | Root `.env`; current placeholder is not rejected by validation |
| `POSTGRES_DB` | Compose `db`, `deploy.sh` (`pg_dump`) | Required (Compose `${...:?}`) | No | Root `.env` |
| `PORT` | backend | Optional, default `3000` | No | Validated non-zero `u16` (`config.rs:37-46`); **not** passed by Compose; hardcoded `3000` in Compose healthcheck and Vite proxy; Docker frontend reaches it via `BACKEND_URL` |
| `CORS_ORIGINS` | backend | Optional, defaults to `http://localhost:5173,http://127.0.0.1:5173` | No | Validated/normalized in `config.rs:53-78`; **not** passed by Compose |
| `RUST_LOG` | backend tracing | Optional | No | Compose default `oobleck_backend=info,tower_http=info`; local default `debug` (`main.rs:20-25`) |
| `VITE_API_BASE` | frontend build | Optional, default `''` (relative `/api`) | Public (never secret) | `frontend/src/lib/api.ts:5`; `VITE_*` values are embedded in the client bundle |
| `BACKEND_IMAGE` / `FRONTEND_IMAGE` | Compose | Required (Compose `${...:?}`) | No | Root `.env.example` sets local image names; `deploy/deploy.sh:42-43` exports registry tags for deploys |
| `FRONTEND_HOST` / `FRONTEND_PORT` | Compose port mapping | Required (Compose `${...:?}`) | No | Root `.env.example` uses `127.0.0.1` / `4000`; production expects `127.0.0.1` behind TLS proxy |
| `BACKEND_URL` | frontend Bun server (`frontend/src/hooks.server.ts`, validated in `frontend/src/env.ts`) | Required (Compose `${...:?}`) | No | Root `.env.example` uses `http://backend:3000` locally; split-server production points to the backend's private origin (strict origin, no path/query/trailing slash) |
| `REGISTRY_IMAGE` | `deploy.sh` | Required on VPS | No | Root `.env`, e.g. `ghcr.io/...` |
| `GHCR_USER` / `GHCR_TOKEN` | `deploy.sh` | Optional; both required only when packages are private | **Yes** (token) | Root `.env` on VPS; read:packages PAT; passed via stdin to `docker login` |
| `IMAGE_TAG` | `deploy.sh`, `rollback.sh` | Required for deploy | No | Commit SHA or last-known-good tag; written to `.current_tag` / `.last_good_tag` |
| `HEALTH_URL` | `deploy.sh` | Optional, defaults to `http://127.0.0.1:${FRONTEND_PORT}/api/health` | No | Root `.env` / deploy environment |
| `REGISTRY_HOST` / `REGISTRY_IMAGE_PREFIX` | CI build/e2e scripts | Required in CI | No | Defined globally in `.gitlab-ci.yml:15-16` |
| `REGISTRY_USERNAME` / `REGISTRY_PASSWORD` | `ci/build-image.sh`, `verify-images` | Required in CI | **Yes** (password) | `.gitlab-ci.yml:212`, `ci/build-image.sh:9-10,59` |
| `REGISTRY_USER` / `REGISTRY_PASSWORD` | `ci/e2e.sh` | Required in CI | **Yes** (password) | `ci/e2e.sh:7-8,40` — **inconsistent username variable name** |
| `SSH_PRIVATE_KEY` | deploy/rollback CI jobs | Required, must be a GitLab **File** variable | **Yes** | Used as a file path for `chmod 600` and `ssh-add` (`.gitlab-ci.yml:321-322,342-343,366-367`) |
| `SSH_KNOWN_HOSTS` | deploy/rollback CI jobs | Required | No (integrity-sensitive) | Written to `~/.ssh/known_hosts` |
| `STAGING_DEPLOY_*`, `PROD_DEPLOY_*` | deploy CI jobs | Required | No | SSH user/host/path; not documented in README |
| `STAGING_HEALTH_URL` / `PROD_HEALTH_URL` | deploy CI jobs | Optional with placeholder fallbacks | No | Fallbacks are `https://staging.example.com/api/health` / `https://quiz.example.com/api/health`; must be set to the real domains |
| CI test DB credentials (`test`/`test`, `ci_password`, `ci_e2e_password`) and CI test JWT secrets | `validate:compose`, `test:backend`, e2e stack | Hardcoded in `.gitlab-ci.yml` | Test-only dummy values | Ephemeral CI containers only; never reuse for staging/production |

### 2.2 Secret-bearing files and build contexts

| Path | Tracked? | Contents | Notes |
| --- | --- | --- | --- |
| `.env` (repo root) | No (gitignored) | `POSTGRES_*`, `JWT_SECRET`, `BACKEND_IMAGE`/`FRONTEND_IMAGE`, `FRONTEND_HOST`/`FRONTEND_PORT`, `BACKEND_URL`, optional `REGISTRY_IMAGE`/`GHCR_*` | Local dev copy currently mode `0664`; same JWT secret and DB password as `backend/.env` on the reviewed machine |
| `backend/.env` | No (gitignored) | `DATABASE_URL`, `JWT_SECRET`, `PORT` | Local non-Docker backend; mode `0664` |
| `.env.example` | Yes | Root template for Compose/deploy | `POSTGRES_PASSWORD=CHANGE_ME_openssl_rand_base64_48`, blank `JWT_SECRET=` (Compose `${...:?}` fails fast) |
| `backend/.env.example` | Yes | Local backend template | `DATABASE_URL` with `CHANGE_ME`, `JWT_SECRET=CHANGE_ME` |
| `.gitignore` (root) | Yes | Global ignores: OS, IDE, `.env` fallback, `.cargo/`, `.bun/` | Split from per-project ignore files |
| `backend/.gitignore` | Yes | Rust `/target/` and `/.cargo/`, backend `.env*` (template exempt), coverage output (`/coverage/`, `/lcov.info`, `/coverage.xml`) | Per-project ignore file |
| `frontend/.gitignore` | Yes | `node_modules`, SvelteKit build (`.svelte-kit`/`build`), Vite temp files, coverage, `.env*` (template exempt) | Per-project ignore file |
| `tests/api/.gitignore` | Yes | Hurl report output | Per-suite ignore file |
| `tests/browser/.gitignore` | Yes | Playwright dependencies, report and test-results | Per-suite ignore file |
| `backend/.idea/*` | No (gitignored `.idea/`) | IDE data source metadata | No plaintext password observed (`secret-storage=master_key`), but local config only |
| `frontend/.dockerignore` | Yes | Excludes `node_modules/`, `.svelte-kit/`, `build/`, `.vscode/`, `.env` | **Does not exclude `.env.*`**; Dockerfile does `COPY . .` |
| `backend/.dockerignore` | Yes | Excludes `target/`, `.idea/`, `.env`, `.env.local` | **Does not exclude `.env.*`**; Dockerfile currently uses selective `COPY` |

---

## 3. What is handled well

- **No real secrets in the tracked tree:** only `.env.example` templates are committed; `.env` / `.env.*` are ignored by the root, frontend, and backend `.gitignore` files (`git ls-files` verified). `.env.example` files are explicitly un-ignored.
- **Fail-fast config validation:** `Config::from_env` (`backend/src/config.rs`) rejects missing `DATABASE_URL`/`JWT_SECRET`, short JWT secrets, invalid ports (including `0`), and malformed CORS origins instead of silently falling back. Error messages are actionable and do not echo secret values.
- **CORS normalization is strict and tested:** scheme/host/port only, no path/query/credentials, default ports dropped; 10 tests cover normalization and invalid input (`backend/tests/config.rs`).
- **Required Compose secrets have no hardcoded fallback:** `POSTGRES_*` and `JWT_SECRET` use `${VAR:?}` (`docker-compose.yml:5-7,22-23`), so a missing value fails fast instead of using a known default. No `env_file:` is used, so only explicitly mapped variables reach containers.
- **No secrets baked into images via Dockerfiles:** neither Dockerfile uses `ARG`/`ENV` for secrets, and the backend Dockerfile copies only source/data/migrations and the entrypoint — not `.env` files. (The frontend `.dockerignore` gap is finding M3.)
- **Same-origin proxy in production:** the frontend Bun server (`frontend/src/hooks.server.ts`) proxies `/api` to the backend inside the Compose network; the backend and database publish no host ports, so API and DB are not directly exposed in the default stack.
- **Registry credentials are piped via stdin, not printed:** `printf '%s' "$REGISTRY_PASSWORD" | docker login ... --password-stdin` and the same for `GHCR_TOKEN`; shell scripts use `set -eu` (no `set -x`), so tokens are not echoed in CI logs.
- **Frontend has no secrets by design:** only public build-time `VITE_API_BASE` exists; README states the frontend has no secrets.
- **Deploy/rollback bookkeeping is sane:** immutable commit-SHA tags, pre-deploy `pg_dump` backup, health polling, `.last_good_tag`/`.current_tag`, and a deploy lock prevent overlapping deploys.
- **Good documentation baseline:** README has a dedicated "Secrets & Configuration" section and documents the Postgres volume password-rotation caveat.

---

## 4. Findings

### High priority

#### H1. The local DB password is still active and also exists in git history

**Locations:** git commits `d0bb7b5`–`772ee83` (`README.md`, `docker-compose.yml`), `.env:2`, `backend/.env:1`.

**Problem:** The initial commits hardcoded a Postgres password in `docker-compose.yml` and `README.md`. The hardening commit `772ee83` removed it from tracked files, but the **same value is still used** in the local `.env` and `backend/.env`. The local JWT secret, by contrast, is not in git history.

**Impact:** Anyone with repo history (or a clone) knows the credential for the local DB. If that password was reused on any reachable database or server, it is compromised. A future `git push` of the repository with full history does not leak a tracked `.env`, but it does expose this active password value.

**Fix:**
1. Rotate the local Postgres password now, generating a URL-safe value (see H2), and update `.env`, `backend/.env`, and any local datasource config.
2. Only rewrite git history if the repository is shared/public and that is acceptable — rotation is the primary control because history rewriting does not invalidate existing clones.
3. Add secret scanning (see L4) so future hardcoded credentials fail CI/pre-commit.

#### H2. `POSTGRES_PASSWORD` is embedded in `DATABASE_URL` without URL-encoding; the documented generation command breaks it

**Locations:** `docker-compose.yml:22`, `.env.example:3`, `backend/.env.example:4,7`, `README.md:74-78,169`.

**Problem:** Compose builds `DATABASE_URL` by raw string interpolation:

```yaml
DATABASE_URL: postgres://${POSTGRES_USER}:${POSTGRES_PASSWORD}@db:5432/${POSTGRES_DB}
```

The docs recommend generating passwords with `openssl rand -base64 48`. Base64 includes `/` (and `+`, `=`), and `/` is **not valid unescaped in URL userinfo**. About 63% of 64-character base64 strings contain at least one `/` (`1 - (63/64)^64`). Verified rendering with a slash password:

```text
DATABASE_URL: postgres://u:a/b@db:5432/d
```

URL parsing ends the authority at that `/`, yielding an invalid/wrong host/path. The `db` container still receives the raw password, so the backend cannot match it. `@`, `:`, `#`, `?` in hand-chosen passwords cause similar problems. This affects Docker Compose deployment; the same caveat applies to anyone writing `DATABASE_URL` by hand from a generated password.

**Impact:** Roughly two out of three documented password generations produce a broken Docker stack (backend fails URL parsing or Postgres auth). This is nondeterministic and likely to be misdiagnosed as a network/DB issue.

**Fix:** Choose one:
- Generate DB passwords as hex (`openssl rand -hex 32`) or URL-safe base64 (`openssl rand -base64 32 | tr '+/' '-_' | tr -d '='`) and update `.env.example`/README/backend template accordingly; **or**
- Percent-encode the password when constructing `DATABASE_URL` (or have Compose accept a separate pre-encoded `DATABASE_URL`), keeping `POSTGRES_PASSWORD` raw for the `db` service.
- Update the guidance for `JWT_SECRET` separately — base64 is fine there because it is not placed in a URL.
- Add a smoke check (CI or local) that `docker compose config` plus backend startup works with a password containing URL-special characters, or explicitly restrict the allowed alphabet.

### Medium priority

#### M1. Weak/placeholder values can pass validation

**Locations:** `backend/src/config.rs:100-102`, `.env.example:3,9`, commit `814d44d` ("Drop stale JWT_SECRET placeholder check").

**Problem:**
- `JWT_SECRET` validation only checks byte length `>= 32`. The previous placeholder `change-me-to-a-long-random-string` is 33 characters, so it passes; any 32-character predictable string also passes. The shorter `CHANGE_ME` in the current template does fail, which is good, but there is no broader placeholder/entropy check.
- `POSTGRES_PASSWORD` has no placeholder validation at all. The template's `CHANGE_ME_openssl_rand_base64_48` is 32 characters and satisfies Compose's non-empty check. A user who copies the template, sets a valid JWT secret, and forgets to replace the DB password starts the stack with a known placeholder password (the DB currently has no host port, which limits exposure).
- The README says the placeholder is deliberately short so copying the template fails validation; that is true for `JWT_SECRET` but not for `POSTGRES_PASSWORD`.

**Fix:**
- In `Config::from_env`, reject known placeholder patterns (e.g. exact previous placeholder, `CHANGE_ME` prefix) in addition to the length check, or track a small denylist. Consider an explicit opt-in env flag for intentional insecure local development instead of silently accepting any 32-char string.
- Have `deploy/deploy.sh` refuse to run when `.env` still contains `CHANGE_ME*` values for `POSTGRES_PASSWORD`/`JWT_SECRET` (or validate in Compose/setup script). Add a README note that the placeholder password is not validated by Compose.
- Prefer generated secrets with higher character diversity (e.g. hex) and document the required minimum consistently.

#### M2. Production defaults allow development CORS origins, and `CORS_ORIGINS` is not configurable through Compose

**Locations:** `backend/src/config.rs:112-118`, `docker-compose.yml:21-24`, `frontend/src/hooks.server.ts`, `frontend/vite.config.ts`.

**Problem:** `CORS_ORIGINS` defaults to `http://localhost:5173,http://127.0.0.1:5173` whenever it is unset. Compose never passes `CORS_ORIGINS` to the backend, so every Docker deployment (including production) uses those development origins. There is no way to configure CORS for the container stack without editing `docker-compose.yml`. In the Docker setup the frontend and API are same-origin through the frontend server proxy, so no cross-origin allowance is needed in production at all — and local Vite dev also proxies `/api`, so the default origins are mostly legacy.

**Impact:** Production retains an allowlist for local development origins. Tokens live in `localStorage` and are sent as `Authorization: Bearer` headers, so CORS is not the primary auth boundary, but exposing a dev-only origin list in production is unnecessary least-privilege drift and makes the config misleading.

**Fix:**
- Pass `CORS_ORIGINS: ${CORS_ORIGINS:-}` in `docker-compose.yml` (an empty value yields no allowed origins because `config.rs` filters empty entries), or explicitly set a production origin list. Document that Docker/same-origin deployments should leave it empty.
- Keep the localhost defaults only for direct local development if needed, or make the default empty and put dev origins in `backend/.env.example`.
- Add a config test for the chosen default.

#### M3. Docker build context can include `.env.*` files despite the README claim

**Locations:** `frontend/.dockerignore:1-5` (only `.env`), `frontend/Dockerfile:8-9` (`COPY . .` + `bun run build`), `frontend/.gitignore:25-28` (ignores `.env.*`), `backend/.dockerignore:1-4`, `README.md:172-173`.

**Problem:** `frontend/Dockerfile` copies the entire frontend context and runs Vite. Vite automatically loads `.env.production` and `.env.production.local` during a production build. The frontend `.dockerignore` excludes `.env` but **not** `.env.*` (despite git ignoring them), so a developer's local `.env.production` / `.env.local` / `.env.production.local` is sent into the build context and can affect the build (e.g. override `VITE_API_BASE`) or be copied into the build stage. The backend `.dockerignore` has the same pattern gap (`.env`, `.env.local` only); its Dockerfile's selective `COPY` currently prevents inclusion, but the ignore file should be defense-in-depth. The README states "Docker images never contain `.env` files (excluded via `.dockerignore`)" which overstates what the ignore patterns actually cover.

**Impact:** Accidental build configuration leakage or wrong builds from local env files; contradicts the documented image hygiene guarantee. Any future non-VITE secret mistakenly placed in a `.env.*` file would enter the frontend build context (not the final frontend runtime image unless Vite embeds it, but still a leak vector).

**Fix:** In both `.dockerignore` files replace individual `.env` lines with `.env*` and re-include the template if needed:

```gitignore
.env*
!.env.example
```

Then update README wording to match. Consider a CI check that fails if `.env*` (other than `.env.example`) appears in a build context, or that verifies `VITE_API_BASE` is not unexpectedly set in built images.

#### M4. Local secret file hygiene: overly broad permissions, duplicated secrets, plaintext MCP config

**Locations:** `.env` and `backend/.env` (both `-rw-rw-r--` / `0664` on reviewed machine), root `.gitignore:10-12`, `backend/.gitignore:6-8`, `frontend/.gitignore:25-28`.

**Problem:** Both local `.env` files are readable by group and other local users. They duplicate the same `JWT_SECRET` (and the same DB password as each other), so rotating one file without the other causes local Docker and non-Docker auth behavior to diverge. Git ignore rules are split across the root global `.gitignore` and the per-project `frontend/.gitignore` / `backend/.gitignore`, so secrets stay untracked, but local file permissions remain overly broad.

**Fix:**
- `chmod 600 .env backend/.env` and any `.env.*` secrets; deploy `.env` should be owner-only (`0600`) too (see M5).
- Treat root `.env` and `backend/.env` as separate environments; generate distinct JWT secrets if tokens should not be accepted across both, and avoid duplicating secrets where possible. If dev values are intentionally shared, document that clearly and never reuse them outside local dev.
- Keep `.env` rules in root `.gitignore` as a global fallback plus each project `.gitignore` (already done); do not whitelist non-template env files.
- Periodically run `git status --ignored` to confirm secret-bearing files stay ignored.

#### M5. `deploy.sh` treats `.env` as shell code, exports all secrets, and creates backups with default permissions

**Locations:** `deploy/deploy.sh:17-22` (`set -a; source .env; set +a`), `:24-30` (GHCR login), `:33-38` (`backups/`, `pg_dump`), `:49-58` (health loop), `:67-73`.

**Problem:**
- `source .env` executes the file as bash rather than parsing key/value pairs. Values containing `$`, backticks, spaces, glob characters, or `#` can be expanded or mangled, and any command in the file runs. It also exports **every** variable in `.env` (including `JWT_SECRET`, `POSTGRES_PASSWORD`, `GHCR_TOKEN`) into the environment of `docker compose` and every child process, broader than needed. Compose itself auto-loads `.env`; the script only needs a few variables for `pg_dump`, image names, and the health URL.
- There is no permission/ownership check on the VPS `.env` before sourcing; the deploy plan requires mode 600 but the script does not enforce it.
- `backups/pre-*.sql.gz` is created with the process umask (typically `0644` when run from a default shell). Backups contain user password hashes, quiz data, and attempt history. The script also has no `umask 077`.
- `docker login` persists the read:packages token into the deploy user's Docker config (`~/.docker/config.json`, base64-encoded); it is never logged out or scoped.
- The deploy lock path `/tmp/oobleck-deploy.lock` is in a world-writable directory (minor symlink/DoS risk).

**Impact:** Potential secret expansion/execution from `.env`, unnecessary secret propagation to child processes, readable backup archives on the host, and lingering registry credentials. On a single-admin VPS these are moderate, but they are easy to harden.

**Fix:**
- Validate `.env` ownership/mode before use (e.g. fail if not `600` and owned by the deploy user) or document `chmod 600` as a required provisioning step.
- Parse only the variables the script needs instead of sourcing the whole file, or keep `source` but avoid `set -a` plus restrict values/quoting; at minimum avoid shell metacharacter pitfalls by enforcing a safe secret alphabet and quoting.
- Add `umask 077` at the top of `deploy.sh` (and ensure `backups/` is `0700`) so backups are not world-readable; consider encrypting or offloading backups.
- Optionally `docker logout ghcr.io` after pull (or use a short-lived token/credential helper), and keep the VPS token read-only (`read:packages`).
- Move the lock file into the project directory (e.g. `./.deploy.lock`) or use a `flock` fd on a root-owned path.

#### M6. CI registry credential names are inconsistent and registry coordinates are duplicated

**Locations:** `.gitlab-ci.yml:15-16,212,218`, `ci/build-image.sh:7-10,59-62`, `ci/e2e.sh:7-8,40-43`, `.gitlab-ci.yml:245-248`; already reported in [`ci-build-stage-review.md`](./ci-build-stage-review.md) §1.

**Problem:** Build and `verify-images` authenticate with `REGISTRY_USERNAME`, while `ci/e2e.sh` requires `REGISTRY_USER` (and both use the same `REGISTRY_PASSWORD`). Unless both username variables are defined in GitLab, one half of the pipeline fails. `REGISTRY_HOST`/`REGISTRY_IMAGE_PREFIX` are duplicated in `.gitlab-ci.yml` and scripts, and `docs/ci-cd-plan.md` describes a different inventory (`GHCR_USER`/`GHCR_TOKEN` for CI, `REGISTRY_IMAGE` as a top-level variable) that does not match the current pipeline jobs.

**Impact:** Pipeline jobs can fail depending on which variable name an operator provisions; registry host/prefix drift could make e2e pull from a different repository than build pushed to.

**Fix:** Pick one username variable name (e.g. `REGISTRY_USER`) and use it in all build/e2e/verify scripts; define registry coordinates once (shared YAML anchor or GitLab CI/CD variable) and derive host/prefix from it; align `docs/ci-cd-plan.md` and README with actual variable names. Reference the existing review item for the full fix list.

#### M7. `PORT` configurability is misleading in the Docker setup; port 3000 is hardcoded in three places

**Locations:** `backend/.env.example:14-17`, `backend/src/config.rs:30-46`, `docker-compose.yml:21-38`, `frontend/vite.config.ts:21`, `frontend/src/env.ts`, `deploy/deploy.sh` (health uses `FRONTEND_PORT`).

**Problem:** The backend honors `PORT` (validated by `parse_port`). However:
- `docker-compose.yml` does not pass `PORT` into the backend container, so setting `PORT` in the root `.env` has no effect on the Docker stack.
- `docker-compose.yml:30` healthcheck hardcodes `3000`, and the Compose frontend's `BACKEND_URL` (`http://backend:3000`) also assumes it. `frontend/vite.config.ts:21` hardcodes `localhost:3000` for dev. Changing the port in Docker requires coordinated edits to the healthcheck and `BACKEND_URL`.

**Impact:** Operators can believe they changed the backend port via `PORT` in `.env` while Compose silently keeps the container on 3000. This is a configuration/documentation trap, though the default works.

**Fix:** Either:
- Document clearly that the Docker stack's backend port is fixed at 3000 (keep the `PORT` note local-dev only); or
- Pass `PORT` through Compose, make the healthcheck use `$${PORT}`, and derive/align `BACKEND_URL` (e.g. expose one shared `${BACKEND_PORT:-3000}` value consistently). Until then, note in `.env.example`/README that `PORT` applies to local non-Docker runs only.

#### M8. Credential and token handling gaps (several carried over from prior reviews)

**Locations:** `backend/src/routes/auth.rs:50-62,100-132`, `backend/src/auth.rs:14-39`, `frontend/src/lib/auth.svelte.ts:3,36-46`, `frontend/src/lib/api.ts:88-107`; prior findings in [`Review.md`](./Review.md) and [`Review-2026-11-21.md`](./Review-2026-11-21.md).

**Problem / remaining items relevant to secrets:**
- **Login timing side channel:** unknown usernames return early (`routes/auth.rs:111-118`) before any Argon2 work; known usernames pay the hash cost, revealing account existence by timing. Previous review flagged this and it remains.
- **JWT stored in `localStorage`:** `frontend/src/lib/auth.svelte.ts` persists the token under `quiz_auth`; any XSS on the origin can exfiltrate it. There is no global `401` handling to clear expired/invalid sessions (`api.ts` request helper only throws `ApiError`), and no server-side revocation/logout.
- **Fixed 7-day lifetime:** `auth.rs:22` hardcodes `7 * 24 * 3600`; no configurable TTL (`JWT_TTL`), no `iss`/`aud` claim validation, no key rotation/`kid` support. Rotating `JWT_SECRET` invalidates all sessions at once.
- **No rate limiting** on login/register (and quiz-generation endpoints) remains open from `Review.md`; Argon2 slows brute force but does not prevent online guessing or registration abuse.
- **Password validation** has a minimum length but no maximum; a huge password request could make Argon2 hash large inputs. Username validation is byte-length only with no character policy.

**Fix (prioritized):** verify a dummy Argon2 hash for unknown usernames to equalize login timing; add per-IP/per-username rate limiting at the reverse proxy or tower layer; add global `401` handling and clear stored auth on expiry; consider an `HttpOnly; Secure; SameSite` cookie or short-lived access + refresh tokens instead of long-lived `localStorage` JWTs; make token TTL configurable and add `iss`/`aud`; cap password length (and define username charset).

### Low priority / hardening

#### L1. `Config` debug output and per-request secret cloning

**Locations:** `backend/src/config.rs:87-93`, `backend/src/auth.rs:56`.

**Problem:** `Config` derives `Debug` while holding `database_url` and `jwt_secret`; any future `tracing::debug!("{config:?}")` would print secrets. `AuthUser` clones the entire `jwt_secret` string on every authenticated request (`state.jwt_secret.clone()`), creating avoidable secret copies/lifetimes in memory. No zeroization (`secrecy`/`zeroize`) is used.

**Fix:** Implement a custom redacted `Debug` for `Config`, or wrap secrets in `secrecy::SecretString`; borrow `&str` for signing/verifying instead of cloning per request (or store `Arc<str>`). Not urgent today since `Config` is not currently logged.

#### L2. Template, README, and plan drift on configurable variables

**Locations:** `.env.example:1-18`, `backend/.env.example:1-21`, `README.md:104-133,154-173`, `.gitlab-ci.yml:308-372`, `docs/ci-cd-plan.md` (§6.2, §6.3, §6.8).

**Problem:**
- Root `.env.example` documents `POSTGRES_*`, `JWT_SECRET`, image vars, `FRONTEND_HOST`/`FRONTEND_PORT`, `BACKEND_URL`, `REGISTRY_IMAGE`, `GHCR_USER/TOKEN`, but not optional Compose/deploy knobs (`RUST_LOG`, `HEALTH_URL`). Backend `.env.example` does not mention `RUST_LOG` (optional) or that `CORS_ORIGINS` defaults are dev-only.
- README's "Secrets & Configuration" file table lists root `.env` as only `POSTGRES_*`, `JWT_SECRET` and omits the image vars, `FRONTEND_HOST`/`FRONTEND_PORT`, `BACKEND_URL`, `REGISTRY_IMAGE`, and `GHCR_*`; it says "every variable is required" while `RUST_LOG` has a default and `HEALTH_URL`/`GHCR_*` are optional.
- CI deploy jobs depend on GitLab variables (`STAGING_DEPLOY_*`, `PROD_DEPLOY_*`, `STAGING_HEALTH_URL`, `PROD_HEALTH_URL`) that are not listed in README; the health URL fallbacks point at `staging.example.com` / `quiz.example.com`, which will fail health verification unless overridden.
- `docs/ci-cd-plan.md` describes a different registry variable inventory and a flat `/opt/oobleck/deploy.sh` layout, while the repo has `deploy/deploy.sh` and `REGISTRY_USERNAME`/`REGISTRY_USER` split.

**Fix:** Keep one canonical variable matrix (this document's §2.1 is a starting point) in README/`.env.example`; add commented optional knobs to `.env.example`; explicitly list required GitLab CI variables and note that the health URL defaults are placeholders; update `ci-cd-plan.md` to match the implemented pipeline.

#### L3. `dotenvy` loading and missing-variable errors

**Locations:** `backend/src/main.rs:16`, `backend/src/bin/seed.rs:162`, `backend/src/bin/seed_gre.rs:442`, `backend/src/config.rs:9`.

**Problem:** All three binaries call `dotenvy::dotenv().ok()`, silently swallowing malformed `.env` errors and loading a `.env` from whatever the current working directory is (searching parents). In Docker the runtime working directory is `/` and no `.env` is copied, so it is benign today; locally, a typo in `.env` silently falls through to "VAR is not set". `ConfigError::MissingEnv` tells Docker users to copy `backend/.env.example` to `backend/.env`, which is misleading in a container where Compose supplies the variables.

**Fix:** Propagate/log `dotenv()` errors instead of `.ok()`, or gate `.env` loading to debug/local builds; tailor `MissingEnv` wording so it mentions the environment/Compose as well as local `.env`.

#### L4. No automated secret scanning and no direct tests for `Config::from_env`

**Locations:** `.gitlab-ci.yml` security stage (only `cargo audit` and `bun audit`), `backend/tests/config.rs` (only `parse_origin`/`parse_port` tests), `docs/ci-cd-plan.md` (§10, planned GitLab Secret Detection/Trivy/SBOM not wired in).

**Problem:** There is no `gitleaks`/GitLab Secret Detection/pre-commit hook to catch committed secrets; history already contains an active DB password (H1). Config validation functions `parse_origin`/`parse_port` are well tested, but `Config::from_env` itself (missing vars, weak/placeholder `JWT_SECRET`, `CORS_ORIGINS` default/empty, `PORT` non-unicode) has no direct tests.

**Fix:** Add a secret-scanning job (GitLab Secret Detection template or `gitleaks`/`trufflehog` with `--redact`) and optionally a pre-commit hook. Refactor config loading to accept an env lookup abstraction (`Fn(&str) -> Result<String, VarError>`) so `from_env` validation is unit-testable without mutating process env, then add tests for required vars, placeholder rejection, defaults, and invalid values. Ensure CI also fails if compose validation is attempted with missing/placeholder secrets in a dedicated check if desired.

#### L5. Container/Docker-level secret exposure and related hardening

**Locations:** `docker-compose.yml:4-24`, `backend/Dockerfile:23-38`, `deploy/deploy.sh:33-38`.

**Problem:** Compose passes secrets as environment variables, visible to anyone with access to the Docker daemon (`docker inspect`, `docker compose config`) and in `/proc/<pid>/environ` inside the container; Docker secrets / file-based secrets are not used. The backend runtime image runs as root (already noted in `Review-2026-11-21.md`). Backups are plaintext gzip (covered in M5). These are accepted trade-offs for a single-host Compose setup but should be explicit.

**Fix (optional / future):** Run the backend as a non-root user; if threat model includes other host users with Docker access, move secrets to file-based secrets or a secret manager and read them in the entrypoint; restrict host access to the Docker socket; encrypt/offload backups. At minimum document who can read `/proc`/Docker env on the VPS.

---

## 5. Priority summary and suggested order of work

| Priority | Item | Summary |
| --- | --- | --- |
| High | H1 | Rotate local DB password that exists in git history |
| High | H2 | Fix DB password generation/URL-encoding so documented `openssl rand` does not break `DATABASE_URL` |
| Medium | M1 | Reject known placeholders/weak secrets for `JWT_SECRET` and `POSTGRES_PASSWORD` |
| Medium | M2 | Remove dev CORS defaults from production; pass `CORS_ORIGINS` through Compose |
| Medium | M3 | Exclude `.env*` in frontend/backend `.dockerignore`; update README claim |
| Medium | M4 | `chmod 600` local `.env` files; stop duplicating secrets |
| Medium | M5 | Harden `deploy.sh` `.env` handling, `umask 077` backups, lock file, registry logout |
| Medium | M6 | Unify `REGISTRY_USER`/`REGISTRY_USERNAME` and registry coordinates; sync docs |
| Medium | M7 | Clarify/fix `PORT` handling between backend, Compose, `BACKEND_URL`, Vite |
| Medium | M8 | Login timing, rate limiting, token storage/expiry/rotation gaps |
| Low | L1–L5 | Redact secret `Debug`, docs/variable matrix, `dotenvy` error handling, secret scanning + config tests, container/backup hardening |

**Suggested order:**
1. Rotate active DB credentials and fix password generation/encoding (H1, H2); add `chmod 600` to local `.env` files (M4).
2. Add placeholder validation and fix CORS/port pass-through + `.dockerignore` patterns (M1, M2, M3, M7).
3. Harden deploy script and CI variable consistency, then add secret scanning and config tests (M5, M6, L4).
4. Address auth-credential items (M8) alongside the stale rate-limiting finding in `Review-2026-11-21.md`.
5. Sync README/docs/plan and complete low-hardening items (L1–L3, L5).
