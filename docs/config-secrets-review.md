# Configuration & Secrets Handling Review — Oobleck

**Date:** 2026-12-31 (updated; originally 2026-12-19)
**Reviewed at:** `7c517ca` (`feature/ci-cd`)
**Scope:** Runtime config loading and validation, `.env`/TOML templates and local files, Docker/Compose secrets, image build contexts, deploy/rollback scripts, GitLab CI credentials, and credential/token handling.
**Status:** The tracked tree still contains no real secrets (only `.env.example` templates), and no local `.env` files are present in this checkout. Open findings: H1, H2, M1, M3 (frontend only), M5, M6 (partial), M7 (partial), M8, L1 (partial), L2, L3 (partial), L4 (partial), L5 (partial), and new L6. Resolved since the previous revision: M2 (CORS removed), M4 (local secret files absent), plus Debug redaction, backend `.dockerignore`, non-root runtime users, and config-layer tests noted in §3. Secret values are intentionally not reproduced in this document.

Related documents: [`Review.md`](./Review.md), [`Review-2026-11-21.md`](./Review-2026-11-21.md), [`ci-build-stage-review.md`](./ci-build-stage-review.md), [`ci-pipeline-review.md`](./ci-pipeline-review.md), [`docker-review.md`](./docker-review.md), [`ci-cd-plan.md`](./ci-cd-plan.md).

---

## Verification performed

| Check | Result |
| --- | --- |
| `git ls-files '*env*'` | Only `.env.example`, `backend/.env.example`, and `frontend/src/vite-env.d.ts` are tracked. No real `.env` file is tracked. |
| `git check-ignore -v` / ignore files | `.env`, `.env.*`, and templates are handled by the root `.gitignore` plus split `backend/.gitignore` / `frontend/.gitignore` (templates explicitly un-ignored). **`backend/config.toml` is not ignored** (see L6). |
| Local secret files | `find` shows no root `.env` or `backend/.env` in the current checkout (only the `.env.example` templates). The previous review's `0664`-permission and duplicate-secret observations could not be rechecked. |
| `git log --all` history | The hardening commit `772ee83` is still present after initial commit `d0bb7b5`; the prior scan found the hardcoded local DB password in `d0bb7b5`–`772ee83`. History has not been rewritten (H1). |
| `cargo test --test config` | 11 passed: host/port parsing, env loading, TOML loading/overrides, missing settings, invalid TOML, invalid values from TOML, and redacted `Debug` output. |
| `docker compose config` with a `/`-containing password | Rendered `DATABASE_URL: postgres://u:a/b@db:5432/d` — still no URL-encoding (H2). |
| Static inspection | Read current `.env*`, `backend/config.toml.example`, `docker-compose.yml`, both Dockerfiles and `.dockerignore`s, `deploy/*.sh`, `ci/*.sh`, `.gitlab-ci.yml`, `backend/src/{config,main,auth,app_state}.rs`, `backend/src/routes/auth.rs`, seed binaries, `backend/tests/config.rs`, `frontend/src/{hooks.server.ts,env.ts,lib/api.ts,lib/auth.svelte.ts}`, `frontend/vite.config.ts`, README, and existing reviews. |

No application or container runtime tests were run for this update (static review, the config test target, and the Compose interpolation check above).

---

## Changes since the 2026-12-19 review

- **CORS support was removed** (main/CORS layer and `CORS_ORIGINS` parsing/tests are gone). The frontend always reaches `/api` same-origin through Vite's dev proxy or the Bun production proxy; README documents that the backend sends no CORS headers. **M2 is resolved.**
- **Backend config is now layered**: an optional TOML file (`$CONFIG_FILE` if set, otherwise `config.toml` in the working directory) provides defaults, then environment variables override them via the `config` crate. `Config::from_layers` is the testable entry point; `ConfigError::Missing` wording was generalized.
- **`HOST` and `PORT` are now required** and validated (`HOST` must be an IP address; `PORT` a non-zero `u16`); Compose passes both explicitly (`0.0.0.0` / `3000`). `RUST_LOG` is also effectively required at startup now because `EnvFilter::try_from_default_env()` has no fallback.
- **`Config` has a redacted `Debug` implementation** with a test; `AppState` moved to `backend/src/app_state.rs`.
- **`backend/.dockerignore` now excludes `.env*`**; `frontend/.dockerignore` still only excludes `.env` (M3 remains open for frontend).
- **Both runtime images switched to non-root users** (`USER 10001:10001` backend, `USER bun:bun` frontend); backend and frontend Compose stop timeouts/healthchecks were also updated (see `docker-review.md`).
- **Local `.env` / `backend/.env` are absent** in this checkout; ignore rules still cover `.env*` templates. **M4 is no longer reproducible as written** (keep VPS `.env` permission hardening under M5).
- **Regression/note:** root `.env.example` no longer documents optional `GHCR_USER`/`GHCR_TOKEN`, even though `deploy.sh` still supports them (L2). `RUST_LOG` became mandatory in code while Compose supplies a default and docs do not clearly explain the difference (L2).

---

## 1. How configuration and secrets flow today

### Local backend development

```text
backend/.env (gitignored) + optional backend/config.toml or $CONFIG_FILE
   │  dotenvy::dotenv().ok()  (backend/src/main.rs:22, seed binaries)
   ▼
Config::load()  (backend/src/config.rs:85-93)
   ├─ Layer 1: TOML file — $CONFIG_FILE (must exist) or config.toml if present
   │            accepts database_url, jwt_secret, host, port (see L6)
   ├─ Layer 2: env vars override TOML (Environment::default())
   ▼
Validation (backend/src/config.rs:119-136)
   ├─ DATABASE_URL   required
   ├─ JWT_SECRET     required, byte length >= 32
   ├─ HOST           required, must parse as an IP address
   └─ PORT           required, non-zero u16
   ▼
AppState { db: PgPool, jwt_secret: String }  (backend/src/app_state.rs)
   ├─ JWT sign / verify (HS256, 7-day exp in backend/src/auth.rs:22)
   └─ AuthUser extractor clones jwt_secret per request (auth.rs:56)

RUST_LOG is read directly by EnvFilter::try_from_default_env() (main.rs:24).
There is no code fallback now, so an unset RUST_LOG fails startup;
Compose supplies oobleck_backend=info,tower_http=info by default.
Config's Debug output redacts database_url and jwt_secret (config.rs:62-73).
```

`seed` and `seed_gre` still only read `DATABASE_URL` (and load `backend/.env` via `dotenvy`); they do not use the layered `Config`.

There is **no CORS configuration anymore**: no `CORS_ORIGINS` environment variable, no CORS layer, and no CORS tests.

### Docker Compose stack

```text
repo root .env (gitignored, auto-loaded by Compose)
   ├─ POSTGRES_USER / POSTGRES_PASSWORD / POSTGRES_DB ──► db service env
   ├─ POSTGRES_* + JWT_SECRET ──► backend service env
   │     DATABASE_URL is composed in YAML:
   │     postgres://${POSTGRES_USER}:${POSTGRES_PASSWORD}@db:5432/${POSTGRES_DB}
   ├─ HOST=0.0.0.0 / PORT=3000 / RUST_LOG (default info) ──► backend env
   ├─ BACKEND_URL ──► frontend env (required; frontend listens on HOST=0.0.0.0:4000)
   ├─ FRONTEND_HOST / FRONTEND_PORT ──► frontend published address (required)
   └─ REGISTRY_IMAGE / GHCR_USER / GHCR_TOKEN / optional deploy vars
         consumed by deploy/deploy.sh (not by the containers)

Images:
  backend/Dockerfile  selective COPY only (src, migrations, data, Cargo.*) — no .env,
                      no config.toml; runs as uid 10001
  frontend/Dockerfile multi-stage bun; COPY . . then bun run --bun build; runs as bun;
                      still relies on frontend/.dockerignore (M3)
  frontend Bun server proxies /api -> BACKEND_URL (http://backend:3000 locally; same origin)
```

The backend container does not read a `.env` or `config.toml` file at runtime; Compose injects variables through `environment:`. `POSTGRES_*` and `JWT_SECRET` still use `${VAR:?}`; all values in `.env.example` are required by Compose. Note that `validate:compose` and the e2e job currently do not define all required Compose variables (tracked as H2 in `docker-review.md`).

### CI / CD (GitLab → VPS)

```text
GitLab CI variables (external, protected/masked as configured in GitLab UI)
   ├─ REGISTRY_HOST / REGISTRY_IMAGE_PREFIX  (global in .gitlab-ci.yml:15-16)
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
| `DATABASE_URL` | backend, `seed`, `seed_gre` | Required | **Yes** (contains DB password) | `backend/.env` locally; accepted from TOML too (L6); composed raw in `docker-compose.yml:22` for Docker (H2) |
| `JWT_SECRET` | backend | Required, `>= 32` bytes | **Yes** | `backend/.env` / root `.env`; accepted from TOML too (L6); Compose requires it via `${JWT_SECRET:?}` (`docker-compose.yml:23`) |
| `POSTGRES_USER` | Compose `db`, `deploy.sh` (`pg_dump`) | Required (Compose `${...:?}`) | No | Root `.env` |
| `POSTGRES_PASSWORD` | Compose `db`, embedded in `DATABASE_URL` | Required (Compose `${...:?}`) | **Yes** | Root `.env`; placeholder is not rejected by validation (M1); raw URL interpolation (H2) |
| `POSTGRES_DB` | Compose `db`, `deploy.sh` (`pg_dump`) | Required (Compose `${...:?}`) | No | Root `.env` |
| `HOST` | backend | Required, valid IP address | No | New required setting (`config.rs:37-42`); `backend/.env.example` uses `127.0.0.1`; Compose passes literal `0.0.0.0` (`docker-compose.yml:24`) |
| `PORT` | backend | Required, non-zero `u16` | No | New required setting (`config.rs:44-52`); `backend/.env.example` uses `3000`; Compose passes literal `3000` (`docker-compose.yml:25`) — not configurable through root `.env` (M7) |
| `CONFIG_FILE` | backend | Optional; when set, the file must exist | No | Path to explicit TOML config (`config.rs:139-144`); read from env after `dotenvy` |
| `config.toml` / `backend/config.toml` | backend | Optional defaults; env overrides | Intended non-secret, **but can hold secret keys** | Working-directory `config.toml`; not gitignored (L6); not copied into backend image |
| `RUST_LOG` | backend tracing | Required at process startup; Compose supplies default `oobleck_backend=info,tower_http=info`; local template `debug` | No | `main.rs:24` uses `try_from_default_env()` with no fallback; docs/templates inconsistent (L2) |
| `CORS_ORIGINS` | — | **Removed** | — | CORS layer and validation were removed; no longer read |
| `VITE_API_BASE` | frontend build | Optional, default `''` (relative `/api`) | Public (never secret) | `frontend/src/lib/api.ts:5`; `VITE_*` values are embedded in the client bundle |
| `BACKEND_IMAGE` / `FRONTEND_IMAGE` | Compose | Required (Compose `${...:?}`) | No | Root `.env.example` sets local image names; `deploy/deploy.sh:42-43` exports registry tags for deploys |
| `FRONTEND_HOST` / `FRONTEND_PORT` | Compose port mapping | Required (Compose `${...:?}`) | No | Root `.env.example` uses `127.0.0.1` / `4000`; production expects `127.0.0.1` behind TLS proxy |
| `BACKEND_URL` | frontend Bun server (`frontend/src/hooks.server.ts`, validated in `frontend/src/env.ts`) | Required (Compose `${...:?}`) | No | Root `.env.example` uses `http://backend:3000` locally; strict origin, no path/query/trailing slash |
| `REGISTRY_IMAGE` | `deploy.sh` | Required on VPS | No | Root `.env`, e.g. `ghcr.io/...` |
| `GHCR_USER` / `GHCR_TOKEN` | `deploy.sh` | Optional; both required only when packages are private | **Yes** (token) | Root `.env` on VPS; no longer documented in `.env.example` (L2); passed via stdin to `docker login` |
| `IMAGE_TAG` | `deploy.sh`, `rollback.sh` | Required for deploy | No | Commit SHA or last-known-good tag; written to `.current_tag` / `.last_good_tag` |
| `HEALTH_URL` | `deploy.sh` | Optional, defaults to `http://127.0.0.1:${FRONTEND_PORT}/api/health` | No | Root `.env` / deploy environment |
| `REGISTRY_HOST` / `REGISTRY_IMAGE_PREFIX` | CI build/e2e/verify scripts | Required in CI | No | Defined once globally in `.gitlab-ci.yml:15-16` |
| `REGISTRY_USERNAME` / `REGISTRY_PASSWORD` | `ci/build-image.sh`, `verify-images` | Required in CI | **Yes** (password) | `.gitlab-ci.yml:212`, `ci/build-image.sh:9-10,59` |
| `REGISTRY_USER` / `REGISTRY_PASSWORD` | `ci/e2e.sh` | Required in CI | **Yes** (password) | `ci/e2e.sh:7-8,40` — **inconsistent username variable name** (M6) |
| `SSH_PRIVATE_KEY` | deploy/rollback CI jobs | Required, must be a GitLab **File** variable | **Yes** | Used as a file path for `chmod 600` and `ssh-add` (`.gitlab-ci.yml:321-322,342-343,366-367`) |
| `SSH_KNOWN_HOSTS` | deploy/rollback CI jobs | Required | No (integrity-sensitive) | Written to `~/.ssh/known_hosts` |
| `STAGING_DEPLOY_*`, `PROD_DEPLOY_*` | deploy CI jobs | Required | No | SSH user/host/path; not documented in README |
| `STAGING_HEALTH_URL` / `PROD_HEALTH_URL` | deploy CI jobs | Optional with placeholder fallbacks | No | Fallbacks are `https://staging.example.com/api/health` / `https://quiz.example.com/api/health`; must be set to real domains |
| CI test DB credentials (`test`/`test`, `ci_password`, `ci_e2e_password`) and CI test JWT secrets | `validate:compose`, `test:backend`, e2e stack | Hardcoded in `.gitlab-ci.yml` | Test-only dummy values | Ephemeral CI containers only; never reuse for staging/production |

### 2.2 Secret-bearing files and build contexts

| Path | Tracked? | Contents | Notes |
| --- | --- | --- | --- |
| `.env` (repo root) | No (gitignored) | `POSTGRES_*`, `JWT_SECRET`, `BACKEND_IMAGE`/`FRONTEND_IMAGE`, `FRONTEND_HOST`/`FRONTEND_PORT`, `BACKEND_URL`, optional `REGISTRY_IMAGE`/`GHCR_*` | Not present in current checkout; previously mode `0664` with same JWT secret/DB password as `backend/.env` |
| `backend/.env` | No (gitignored) | `DATABASE_URL`, `JWT_SECRET`, `RUST_LOG`, `HOST`, `PORT` | Not present in current checkout |
| `backend/config.toml` | **No protection** (not gitignored) | Optional non-secret defaults intended; parser accepts secret keys too | See L6; `config.toml.example` is tracked |
| `.env.example` | Yes | Root template for Compose/deploy | `POSTGRES_PASSWORD=CHANGE_ME_openssl_rand_base64_48`, blank `JWT_SECRET=` (Compose `${...:?}` fails fast); still no GHCR comments |
| `backend/.env.example` | Yes | Local backend template | `DATABASE_URL` with `CHANGE_ME`, `JWT_SECRET=CHANGE_ME`, `RUST_LOG`, `HOST=127.0.0.1`, `PORT=3000` |
| `backend/config.toml.example` | Yes | Example layered TOML defaults | Only `host` and `port`; comments warn not to put secrets in TOML |
| `.gitignore` (root) | Yes | Global ignores: OS, IDE, `.env`/`.env.*` fallback, `.cargo/`, `.bun/` | Split from per-project ignore files; does not ignore `config.toml` (L6) |
| `backend/.gitignore` | Yes | Rust `/target/` and `/.cargo/`, backend `.env*` (template exempt), coverage output | Does not ignore `/config.toml` (L6) |
| `frontend/.gitignore` | Yes | `node_modules`, SvelteKit build (`.svelte-kit`/`build`), Vite temp files, coverage, `.env*` (template exempt) | Per-project ignore file |
| `tests/api/.gitignore` | Yes | Hurl report output | Per-suite ignore file |
| `tests/browser/.gitignore` | Yes | Playwright dependencies, report and test-results | Per-suite ignore file |
| `frontend/.dockerignore` | Yes | Excludes `node_modules/`, `.svelte-kit/`, `build/`, coverage, `.vscode/`, `.env` | **Still does not exclude `.env.*`**; Dockerfile does `COPY . .` (M3) |
| `backend/.dockerignore` | Yes | Excludes `target/`, `.cargo/`, coverage, `.vscode/`, `.env*` | Fixed since previous review; does not exclude `config.toml` (L6 defense-in-depth) |

---

## 3. What is handled well

- **No real secrets in the tracked tree:** only `.env.example` templates are committed; `.env` / `.env.*` are ignored by the root, frontend, and backend `.gitignore` files (`git ls-files` verified). No local `.env` files are present in this checkout.
- **Fail-fast layered config validation:** `Config::load` / `from_layers` (`backend/src/config.rs`) rejects missing `DATABASE_URL`/`JWT_SECRET`/`HOST`/`PORT`, short JWT secrets, invalid hosts, invalid ports (including `0`), and malformed TOML instead of silently falling back. Error messages do not echo secret values.
- **Redacted `Config` Debug output:** implemented (`config.rs:62-73`) and covered by a test, so debug-logging the config cannot print `database_url` or `jwt_secret`.
- **Config validation is tested:** 11 tests in `backend/tests/config.rs` cover host/port parsing, env/TOML layering and override precedence, missing required settings, invalid TOML, invalid values from TOML, and Debug redaction. (Placeholder checks are still untested — M1/L4.)
- **Required Compose secrets have no hardcoded fallback:** `POSTGRES_*` and `JWT_SECRET` use `${VAR:?}`, and no `env_file:` is used, so only explicitly mapped variables reach containers.
- **No secrets baked into images via Dockerfiles:** neither Dockerfile uses `ARG`/`ENV` for secrets; backend copies only source/data/migrations/binaries and the entrypoint (not `.env` or `config.toml`), and backend `.dockerignore` now covers `.env*`. (Frontend `.dockerignore` gap is M3.)
- **Non-root runtime images:** backend runs as uid/gid `10001:10001`; frontend runs as `bun:bun`. (Compose container hardening remains tracked in `docker-review.md`.)
- **No CORS drift:** CORS support and the dev-origin default were removed entirely; the frontend Bun server proxies `/api` same-origin inside the Compose network, and the backend and database publish no host ports.
- **Registry credentials are piped via stdin, not printed:** `printf '%s' "$REGISTRY_PASSWORD" | docker login ... --password-stdin` and the same for `GHCR_TOKEN`; shell scripts use `set -eu` (no `set -x`), so tokens are not echoed in CI logs.
- **Frontend has no secrets by design:** only public build-time `VITE_API_BASE` and non-secret runtime `BACKEND_URL` exist; README states the frontend has no secrets.
- **Deploy/rollback bookkeeping is sane:** immutable commit-SHA tags, pre-deploy `pg_dump` backup, health polling, `.last_good_tag`/`.current_tag`, and a deploy lock prevent overlapping deploys.
- **Better documentation baseline:** README documents layered backend config/TOML, required `HOST`/`PORT`, the removed CORS behavior, and the Postgres volume password-rotation caveat. `docker-review.md` covers Docker-specific findings.

---

## 4. Findings

### Resolved / no longer applicable since the previous review

- **M2 (resolved):** `CORS_ORIGINS` no longer exists in config/templates/tests, and the CORS layer was removed from `main.rs`. Production no longer carries development origin defaults; same-origin proxying is documented in README and `docs/authentication.md`.
- **M4 (not reproducible in current checkout):** root `.env` and `backend/.env` are absent, so the `0664` permission and duplicated-secret issue cannot be rechecked here. Ignore rules remain correct; VPS `.env` permission enforcement is still part of M5.
- **Partially completed items tracked below:** backend `.dockerignore` now excludes `.env*` (M3 backend side done); Config Debug is redacted (L1 remaining clone); runtime images run non-root (L5 remaining env exposure); config-layer validation has direct tests (L4 remaining placeholder tests/secret scanning); registry coordinates are centralized in `.gitlab-ci.yml` (M6 remaining variable-name/doc drift).

### High priority

#### H1. The local DB password is still present in git history and its rotation is unverified

**Locations:** git commits `d0bb7b5`–`772ee83` (`README.md`, `docker-compose.yml`); previously `.env` / `backend/.env` (both absent in current checkout).

**Problem:** The initial commits hardcoded a Postgres password in `docker-compose.yml` and `README.md`. The hardening commit `772ee83` removed it from tracked files, but the value remains in reachable history and is not shown to have been rotated. The local `.env` files that previously reused this value are no longer present in this checkout, so active local use could not be verified either way. The local JWT secret, by contrast, was not found in history.

**Impact:** Anyone with repo history (or a clone) knows the credential. If that password is still used on any local/other database or server, it is compromised. A future push with full history exposes the value even though no `.env` is tracked.

**Fix:**
1. Confirm whether the old password is still in use anywhere; if so, rotate it now and update any remaining `.env` / datasource configs.
2. Only rewrite git history if the repository is shared/public and that is acceptable — rotation is the primary control because history rewriting does not invalidate existing clones.
3. Add secret scanning (see L4) so future hardcoded credentials fail CI/pre-commit.
4. Re-enforce local/VPS `.env` permissions (`chmod 600`) when provisioning; see M5.

#### H2. `POSTGRES_PASSWORD` is embedded in `DATABASE_URL` without URL-encoding; the documented generation command breaks it

**Locations:** `docker-compose.yml:22`, `.env.example:2`, `backend/.env.example:4`, `README.md:76,190`, `backend/src/config.rs:27`.

**Problem:** Compose still builds `DATABASE_URL` by raw string interpolation:

```yaml
DATABASE_URL: postgres://${POSTGRES_USER}:${POSTGRES_PASSWORD}@db:5432/${POSTGRES_DB}
```

The docs/templates still recommend generating secrets with `openssl rand -base64 48` (and the placeholder name says `base64_48`). Base64 includes `/` (and `+`, `=`), and `/` is **not valid unescaped in URL userinfo**. About 63% of 64-character base64 strings contain at least one `/` (`1 - (63/64)^64`). Re-verified at current HEAD:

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

**Locations:** `backend/src/config.rs:123-125`, `.env.example:2`, `backend/.env.example:15`, `README.md:91-95`, commit `814d44d` ("Drop stale JWT_SECRET placeholder check").

**Problem:**
- `JWT_SECRET` validation still only checks byte length `>= 32`. The previous placeholder `change-me-to-a-long-random-string` is 33 characters, so it passes; any 32-character predictable string also passes. The shorter `CHANGE_ME` in the current template does fail, which is good, but there is no broader placeholder/entropy check, and the new config tests do not cover placeholders.
- `POSTGRES_PASSWORD` has no placeholder validation at all. The template's `CHANGE_ME_openssl_rand_base64_48` is 32 characters and satisfies Compose's non-empty check. A user who copies the template, sets a valid JWT secret, and forgets to replace the DB password starts the stack with a known placeholder password (the DB currently has no host port, which limits exposure).
- README says copying a template without editing it fails validation; that is true for `JWT_SECRET` (`CHANGE_ME` too short; root template blank) but not for `POSTGRES_PASSWORD`.

**Fix:**
- In `Config::from_layered` / `Config::load`, reject known placeholder patterns (e.g. exact previous placeholder, `CHANGE_ME` prefix) in addition to the length check, or track a small denylist. Consider an explicit opt-in env flag for intentional insecure local development instead of silently accepting any 32-char string.
- Have `deploy/deploy.sh` refuse to run when `.env` still contains `CHANGE_ME*` values for `POSTGRES_PASSWORD`/`JWT_SECRET` (or validate in Compose/setup script). Add a README note that the placeholder password is not validated by Compose.
- Prefer generated secrets with higher character diversity (e.g. hex) and document the required minimum consistently.

#### M3. Frontend Docker build context can include `.env.*` files despite the README claim — Partially resolved (backend fixed)

**Locations:** `frontend/.dockerignore:11` (only `.env`), `frontend/Dockerfile:8-9` (`COPY . .` + `bun run build`), `frontend/.gitignore` (ignores `.env.*`), `backend/.dockerignore:10` (now `.env*` — fixed), `README.md` "Secrets & Configuration" section.

**Problem:** `frontend/Dockerfile` copies the entire frontend context and runs Vite. Vite automatically loads `.env.production` and `.env.production.local` during a production build. The frontend `.dockerignore` excludes `.env` but **not `.env.*`** (despite git ignoring them), so a developer's local `.env.production` / `.env.local` / `.env.production.local` is sent into the build context and can affect the build (e.g. override `VITE_API_BASE`) or be copied into the build stage. The backend `.dockerignore` gap was fixed (`.env*`), and its Dockerfile's selective `COPY` also prevents inclusion. The README still states "Docker images never contain `.env` files (excluded via `.dockerignore`)", which overstates coverage for the frontend.

**Impact:** Accidental build configuration leakage or wrong builds from local env files; contradicts the documented image hygiene guarantee. Any future non-VITE secret mistakenly placed in a `.env.*` file would enter the frontend build context (not the final frontend runtime image unless Vite embeds it, but still a leak vector).

**Fix:** In `frontend/.dockerignore` replace the `.env` line with `.env*` (add `!.env.example` only if the template is actually wanted in the build context — it is not needed). Then update README wording to match. Consider a CI check that fails if `.env*` (other than `.env.example`) appears in a build context, or that verifies `VITE_API_BASE` is not unexpectedly set in built images.

#### M5. `deploy.sh` treats `.env` as shell code, exports all secrets, and creates backups with default permissions

**Locations:** `deploy/deploy.sh:13-14` (lock), `:17-22` (`set -a; source .env; set +a`), `:24` (`REGISTRY_IMAGE`), `:27-30` (GHCR login), `:33-38` (`backups/`, `pg_dump`), `:49-58` (health loop).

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

#### M6. CI registry credential names are inconsistent and CI/docs variable inventory still drifts — Partially resolved

**Locations:** `.gitlab-ci.yml:15-16` (global `REGISTRY_HOST`/`REGISTRY_IMAGE_PREFIX`), `:212`, `ci/build-image.sh:7-10,59`, `ci/e2e.sh:5-8,40-43`, `docs/ci-cd-plan.md:283-285,532`, `.env.example` (GHCR comments removed), `README.md`.

**Problem:** Build and `verify-images` authenticate with `REGISTRY_USERNAME`, while `ci/e2e.sh` requires `REGISTRY_USER` (and both use the same `REGISTRY_PASSWORD`). Unless both username variables are defined in GitLab, one half of the pipeline fails. Registry host/prefix are now defined once globally in `.gitlab-ci.yml` (improvement), and scripts consume the variables. However `docs/ci-cd-plan.md` still describes a different inventory (`GHCR_USER`/`GHCR_TOKEN` for CI, `REGISTRY_IMAGE` as a top-level CI variable, flat `/opt/.../deploy.sh` layout), README does not list CI deploy variables, and root `.env.example` dropped the comments documenting optional `GHCR_USER`/`GHCR_TOKEN` even though `deploy.sh` still uses them.

**Impact:** Pipeline jobs can fail depending on which variable name an operator provisions; registry/deploy docs drift and private-registry deploy setup is under-documented.

**Fix:** Pick one username variable name (e.g. `REGISTRY_USER`) and use it in all build/e2e/verify scripts; keep registry coordinates defined once and derive host/prefix consistently; align `docs/ci-cd-plan.md` and README with actual variable names and `deploy/deploy.sh` paths; restore commented `GHCR_USER`/`GHCR_TOKEN` guidance in `.env.example`.

#### M7. Backend port remains fixed at 3000 in Compose despite required `PORT` — Partially resolved

**Locations:** `backend/.env.example:20-24`, `backend/src/config.rs:44-52`, `docker-compose.yml:24-25,33`, `.env.example:20`, `frontend/vite.config.ts:27`, `frontend/src/env.ts`, `deploy/deploy.sh:49`.

**Problem:** The backend now requires `HOST` and `PORT` explicitly (validated by `parse_host`/`parse_port`), and Compose passes literal `HOST: 0.0.0.0` and `PORT: 3000` (`docker-compose.yml:24-25`). This fixes the previous "optional default" ambiguity but keeps the port hardwired:
- Setting `PORT` in the root `.env` has no effect on the Docker stack because Compose uses a literal `3000`, not interpolation.
- `docker-compose.yml:33` healthcheck hardcodes `3000`, the Compose frontend's `BACKEND_URL` (`http://backend:3000` in `.env.example:20`) assumes it, and `frontend/vite.config.ts:27` hardcodes `localhost:3000` for dev. Changing the port requires coordinated edits to healthcheck and `BACKEND_URL`.

**Impact:** Operators can believe they changed the backend port via `PORT` while Compose silently keeps the container on 3000. Documentation improved (README/templates mark `HOST` and `PORT` required and mention Compose values), so this is mostly a configuration-coupling/documentation trap now.

**Fix:** Either:
- Document clearly that the Docker stack's backend port is fixed at 3000 (keep the `PORT` note local-dev only), remove any implication that root `.env` `PORT` changes Compose, and keep the required `PORT` local template; or
- Pass `PORT` through Compose as an interpolated variable (e.g. `${BACKEND_PORT:-3000}` set for both backend and healthcheck via `$${PORT}`) and derive/align `BACKEND_URL` consistently. Until then, note the fixed Compose port explicitly in README.

#### M8. Credential and token handling gaps (several carried over from prior reviews)

**Locations:** `backend/src/routes/auth.rs:50-62,100-124`, `backend/src/auth.rs:14-39,56`, `frontend/src/lib/auth.svelte.ts:3,36-46`, `frontend/src/lib/api.ts:88-107`; prior findings in [`Review.md`](./Review.md) and [`Review-2026-11-21.md`](./Review-2026-11-21.md).

**Problem / remaining items relevant to secrets:**
- **Login timing side channel:** unknown usernames return early (`routes/auth.rs:111-118`) before any Argon2 work; known usernames pay the hash cost, revealing account existence by timing. Previous review flagged this and it remains.
- **JWT stored in `localStorage`:** `frontend/src/lib/auth.svelte.ts` persists the token under `quiz_auth`; any XSS on the origin can exfiltrate it. There is no global `401` handling to clear expired/invalid sessions (`api.ts` request helper only throws `ApiError`), and no server-side revocation/logout.
- **Fixed 7-day lifetime:** `auth.rs:22` hardcodes `7 * 24 * 3600`; no configurable TTL (`JWT_TTL`), no `iss`/`aud` claim validation, no key rotation/`kid` support. Rotating `JWT_SECRET` invalidates all sessions at once.
- **No rate limiting** on login/register (and quiz-generation endpoints) remains open from `Review.md`; Argon2 slows brute force but does not prevent online guessing or registration abuse.
- **Password validation** has a minimum length but no maximum; a huge password request could make Argon2 hash large inputs. Username validation is byte-length only (3–32 bytes) with no character policy.

**Fix (prioritized):** verify a dummy Argon2 hash for unknown usernames to equalize login timing; add per-IP/per-username rate limiting at the reverse proxy or tower layer; add global `401` handling and clear stored auth on expiry; consider an `HttpOnly; Secure; SameSite` cookie or short-lived access + refresh tokens instead of long-lived `localStorage` JWTs; make token TTL configurable and add `iss`/`aud`; cap password length (and define username charset).

### Low priority / hardening

#### L1. Per-request secret cloning remains; `Config` Debug is now redacted — Partially resolved

**Locations:** `backend/src/config.rs:62-73` (redacted Debug — fixed), `backend/src/auth.rs:56` (`state.jwt_secret.clone()`), `backend/src/app_state.rs` (derived `Clone` with `String` secret), `backend/tests/config.rs` (`debug_output_redacts_secrets`).

**Problem:** The accidental `Debug` leak risk is fixed and tested. However, `AuthUser` still clones the entire `jwt_secret` string on every authenticated request (`state.jwt_secret.clone()`), and `AppState` derives `Clone` over a plain `String`. No zeroization (`secrecy`/`zeroize`) is used, leaving avoidable secret copies/lifetimes in memory.

**Fix:** Borrow `&str` for signing/verifying instead of cloning per request, or store `Arc<str>`/`Arc<String>` in `AppState`. Optionally wrap secrets in `secrecy::SecretString` and use `zeroize` when secrets are dropped/replaced. Not urgent today because secrets are not currently logged.

#### L2. Template, README, and plan drift on configurable variables

**Locations:** `.env.example:1-24`, `backend/.env.example:1-24`, `backend/config.toml.example`, `README.md` (Secrets & Configuration, Project Layout), `.gitlab-ci.yml:308-372`, `docs/ci-cd-plan.md` (§6.2, §6.3, §6.8).

**Problem:**
- `backend/.env.example` now documents `RUST_LOG`, `HOST`, `PORT`, and README documents layered TOML — good — but `RUST_LOG` is now required by `main.rs:24` with no fallback while Compose supplies a default and README does not clearly state the local/Docker difference.
- Root `.env.example` documents required Compose vars, but not optional `RUST_LOG`/`HEALTH_URL`, and the comments documenting optional `GHCR_USER`/`GHCR_TOKEN` were removed even though `deploy.sh` still supports them.
- README's "Secrets & Configuration" file table lists root `.env` as only `POSTGRES_*`, `JWT_SECRET` and omits the image vars, `FRONTEND_HOST`/`FRONTEND_PORT`, `BACKEND_URL`, `REGISTRY_IMAGE`, and `GHCR_*`; it says "every variable is required" while `RUST_LOG` has a Compose default and `HEALTH_URL`/`GHCR_*` are optional. README's Project Layout still lists `config.rs` as "Config + shared AppState" after AppState moved to `app_state.rs`.
- CI deploy jobs depend on GitLab variables (`STAGING_DEPLOY_*`, `PROD_DEPLOY_*`, `STAGING_HEALTH_URL`, `PROD_HEALTH_URL`) that are not listed in README; the health URL fallbacks point at `staging.example.com` / `quiz.example.com`, which will fail health verification unless overridden.
- `docs/ci-cd-plan.md` describes a different registry variable inventory and a flat `/opt/oobleck/deploy.sh` layout, while the repo has `deploy/deploy.sh` and separately named registry username variables.

**Fix:** Keep one canonical variable matrix (this document's §2.1 is a starting point) in README/`.env.example`; add commented optional knobs to `.env.example` (including GHCR vars and `HEALTH_URL`); explicitly list required GitLab CI variables and note that health URL defaults are placeholders; clarify `RUST_LOG` requirement; update `ci-cd-plan.md` and README layout to match the implemented pipeline/modules.

#### L3. `dotenvy` loading and missing-variable errors — Partially resolved

**Locations:** `backend/src/main.rs:22`, `backend/src/config.rs:19-21`, `backend/src/bin/seed.rs:165,168`, `backend/src/bin/seed_gre.rs:443,446`.

**Problem:** All three binaries still call `dotenvy::dotenv().ok()`, silently swallowing malformed `.env` errors and loading a `.env` from whatever the current working directory is (searching parents). `Config::load` also resolves `config.toml` relative to the current working directory. In Docker the runtime working directory is `/` and no `.env`/`config.toml` is copied, so it is benign today; locally, a typo in `.env` silently falls through to "VAR is not set". `ConfigError::Missing` wording was improved to mention the environment or config file, but `seed`/`seed_gre` still say "copy backend/.env.example to backend/.env", which is misleading in a container where Compose supplies the variables.

**Fix:** Propagate/log `dotenv()` errors instead of `.ok()`, or gate `.env` loading to debug/local builds; tailor seed `Missing` wording so it mentions the environment/Compose as well as local `.env`; document config file/`.env` CWD resolution.

#### L4. No automated secret scanning; config tests improved but placeholder checks are still absent — Partially resolved

**Locations:** `.gitlab-ci.yml` security stage (only `cargo audit` and `bun audit`), `backend/tests/config.rs` (11 tests now), `docs/ci-cd-plan.md` (§10, planned GitLab Secret Detection/Trivy/SBOM not wired in).

**Problem:** There is still no `gitleaks`/GitLab Secret Detection/pre-commit hook to catch committed secrets; history already contains an active DB password (H1). Config tests now exercise `parse_host`/`parse_port` and `Config::from_layers` (layering, missing vars, invalid TOML, Debug redaction), which closes the previous "no direct config tests" gap for most paths. Still missing: tests for placeholder/weak `JWT_SECRET` rejection, tests of `Config::load` file-path behavior (`CONFIG_FILE` missing-file failure/default absence), and coverage for `POSTGRES_PASSWORD` placeholder enforcement since no such check exists yet.

**Fix:** Add a secret-scanning job (GitLab Secret Detection template or `gitleaks`/`trufflehog` with `--redact`) and optionally a pre-commit hook. Add placeholder/weak-secret tests alongside the M1 validation. Add tests around `config_file_path`/`Config::load` precedence (e.g., required `CONFIG_FILE` missing fails, default `config.toml` absence is allowed). Ensure CI also fails if compose validation is attempted with missing/placeholder secrets in a dedicated check if desired.

#### L5. Container/Docker-level secret exposure remains; non-root runtime is resolved — Partially resolved

**Locations:** `docker-compose.yml:4-26`, `backend/Dockerfile:21-41`, `frontend/Dockerfile:18-38`, `deploy/deploy.sh:33-38`.

**Problem:** Compose still passes secrets as environment variables, visible to anyone with access to the Docker daemon (`docker inspect`, `docker compose config`) and in `/proc/<pid>/environ` inside the container; Docker secrets / file-based secrets are not used. The backend and frontend runtime images now run as non-root users (`USER 10001:10001` and `USER bun:bun`), resolving the previous root concern. Backups remain plaintext gzip (covered in M5). These are accepted trade-offs for a single-host Compose setup but should be explicit.

**Fix (optional / future):** If the threat model includes other host users with Docker access, move secrets to file-based secrets or a secret manager and read them in the entrypoint; restrict host access to the Docker socket; encrypt/offload backups. At minimum document who can read `/proc`/Docker env on the VPS. Remaining Compose hardening (`cap_drop`, `no-new-privileges`, optional `read_only`) is tracked in `docker-review.md` M3.

#### L6. New TOML config layer is not gitignored and accepts secret-bearing keys

**Locations:** `backend/src/config.rs:78-93,119-128`, `backend/config.toml.example`, `README.md:169-188`, `.gitignore`, `backend/.gitignore`, `backend/.dockerignore`.

**Problem:** `Config::load` now reads a TOML file (`backend/config.toml` or `$CONFIG_FILE`) and can supply `database_url` and `jwt_secret` from it, even though `config.toml.example`/README say secrets belong in the environment and README marks `config.toml` as not gitignored ("never put secrets here"). Neither `.gitignore` nor `backend/.gitignore` ignores `config.toml`, and `backend/.dockerignore` only excludes `.env*` (the backend Dockerfile's selective `COPY` currently prevents it from entering the image, but the ignore file has no defense-in-depth). An accidental local `config.toml` containing `DATABASE_URL`/`JWT_SECRET` would be committed and tracked. In addition, TOML parse errors are propagated as `ConfigError::Load(err.to_string())` without redaction, so startup error logging should be checked if a config file contains secrets.

**Impact:** Low likelihood, high impact if a developer copies secrets into the now-supported config file and commits it; contradicts the stated "secrets only in env/.env" model.

**Fix:** Prefer one of:
- Add `backend/config.toml` to `backend/.gitignore` (with `!/config.toml.example`) and add `config.toml` to `backend/.dockerignore`; or
- Restrict the TOML layer to non-secret fields (`host`, `port`) and always require `DATABASE_URL`/`JWT_SECRET` from the environment, so secrets cannot be supplied from a tracked file.
Also sanitize/review `ConfigError::Load` messages before logging.

---

## 5. Priority summary and suggested order of work

| Priority | Item | Status | Summary |
| --- | --- | --- | --- |
| High | H1 | Open | Confirm/rotate DB password exposed in git history; local `.env` files are absent now but history still exposes the value |
| High | H2 | Open | Fix DB password generation/URL-encoding so documented `openssl rand` does not break `DATABASE_URL` |
| Medium | M1 | Open | Reject known placeholders/weak secrets for `JWT_SECRET` and `POSTGRES_PASSWORD` |
| Medium | M3 | Partial | Backend `.dockerignore` fixed; still exclude `.env*` in `frontend/.dockerignore` and update README claim |
| Medium | M5 | Open | Harden `deploy.sh` `.env` handling, `umask 077` backups, lock file, registry logout |
| Medium | M6 | Partial | Registry coordinates centralized; unify `REGISTRY_USER`/`REGISTRY_USERNAME`, sync CI docs and GHCR template guidance |
| Medium | M7 | Partial | `HOST`/`PORT` now required and Compose passes literals; port 3000 still hardcoded and not configurable in Compose |
| Medium | M8 | Open | Login timing, rate limiting, token storage/expiry/rotation gaps |
| Low | L1 | Partial | `Config` Debug redaction done; per-request secret clone/zeroization remains |
| Low | L2 | Open | Docs/variable matrix drift (`RUST_LOG`, GHCR vars, root `.env` table, CI variables, plan) |
| Low | L3 | Partial | Missing-var wording improved; `dotenvy` error/cwd handling and seed messages remain |
| Low | L4 | Partial | Config tests added; secret scanning and placeholder/config-file tests remain |
| Low | L5 | Partial | Non-root images done; env-based secret exposure/backup hardening remain |
| Low | L6 | New | `config.toml` not gitignored and accepts secret keys; restrict or ignore it |
| ~~Resolved~~ | ~~M2~~ | Resolved | CORS support and `CORS_ORIGINS` removed; same-origin proxy only |
| ~~Resolved~~ | ~~M4~~ | N/A now | Local `.env` files absent in current checkout; keep VPS permission hardening in M5 |

**Suggested order:**
1. Confirm/rotate DB credentials and fix password generation/encoding (H1, H2); enforce `chmod 600` for deploy `.env` (M5).
2. Add placeholder validation and close remaining frontend `.dockerignore` + port/config-file gaps (M1, M3, M7, L6).
3. Harden `deploy.sh` and CI variable consistency, then add secret scanning and remaining config tests (M5, M6, L4).
4. Address auth-credential items (M8) alongside the stale rate-limiting finding in `Review-2026-11-21.md`.
5. Sync README/docs/plan and complete low-hardening items (L1–L3, L5).
