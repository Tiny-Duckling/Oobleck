# Oobleck — Quiz-Taking Website

A full-stack quiz application: **Axum (Rust)** backend + **SvelteKit (Svelte 5)** frontend + **PostgreSQL**.

## Features

- User accounts (register/login) with JWT auth and argon2 password hashing
- Browse pre-loaded quizzes, tagged with subjects (e.g. Rust, Physics, GregMat GRE Vocabulary)
- Take a quiz (multiple-choice), graded server-side — correct answers never leak to the client
- Instant score + per-question review after submitting
- Personal score history
- Practice quiz generator: pick a subject (e.g. GregMat GRE Vocabulary) and get a
  quiz built from random questions of that subject
- Five GRE vocabulary question types: word→meaning, meaning→word (production
  recall), synonyms, cloze (fill the blank in an example sentence) and odd-one-out

## Project Layout

```
backend/            Axum API (Rust)
  migrations/       SQLx migrations (schema)
  data/             GregMat GRE vocabulary word list (used by seed_gre)
  src/
    lib.rs          library crate: modules exposed for tests/consumers
    main.rs         server entrypoint (thin binary wiring the library)
    auth.rs         JWT creation/verification + AuthUser extractor
    config.rs       layered config loading + validation
    error.rs       AppError -> HTTP responses
    routes/         auth, quizzes, history handlers
  config/
    default.toml    tracked non-secret defaults
    <OOBLECK_ENV>.toml  optional per-environment overrides
    local.toml      gitignored local overrides
  tests/            integration tests (config layering, ...)
  src/bin/seed.rs   seed binary: loads 3 sample quizzes
  src/bin/seed_gre.rs  seed binary: loads 37 GRE vocabulary quizzes (~2,050 questions)
  data/gregmat_words.json  GregMat GRE word list (1,109 words: synonyms, definitions, examples)
frontend/          SvelteKit app (Svelte 5, TypeScript)
  src/lib/api.ts   typed API client
  src/lib/auth.svelte.ts  auth store (runes, persisted to localStorage)
  src/routes/       pages: home, login, register, quiz/[id], history, attempts/[id]
docs/              Architecture and planning documentation
  postgresql-features.md     PostgreSQL-specific features & patterns used
  seaquery-adoption-plan.md  Pre-adoption roadmap & prerequisites for SeaQuery
  ci-cd-plan.md              CI/CD pipeline specification & deployment flow
```

## API

| Method | Path                      | Auth   | Description                              |
| ------ | ------------------------- | ------ | ---------------------------------------- |
| POST   | `/api/auth/register`      | —      | Create account, returns JWT              |
| POST   | `/api/auth/login`         | —      | Login, returns JWT                       |
| GET    | `/api/quizzes`            | —      | List quizzes with question counts        |
| POST   | `/api/quizzes/generate`   | Bearer | Create a practice quiz from N random questions of a subject |
| GET    | `/api/quizzes/:id`        | —      | Quiz detail (no correct answers exposed) |
| POST   | `/api/quizzes/:id/submit` | Bearer | Submit answers, grade, store attempt     |
| GET    | `/api/attempts/:id`       | Bearer | Review one of your past attempts         |
| GET    | `/api/me/history`         | Bearer | Current user's attempt history           |

## Setup

### 1. PostgreSQL

Create a database and user (pick your own password; use the same one in
`backend/.env` below):

```sql
CREATE USER quizadmin WITH PASSWORD '<your-password>';
CREATE DATABASE quizdevdb02 OWNER quizadmin;
```

### 2. Backend

```bash
cd backend
cp .env.example .env   # gitignored; never commit this file
# Edit backend/.env and set real values:
#   DATABASE_URL=postgres://quizadmin:<your-password>@localhost:5432/quizdevdb02
#   JWT_SECRET=<output of: openssl rand -base64 48>   (>= 32 chars, required)
#   HOST=127.0.0.1  (optional; defaults in config/default.toml; Compose uses 0.0.0.0)
#   PORT=3000   (optional; defaults in config/default.toml)

cargo run --bin seed      # run migrations + load 3 sample quizzes
cargo run --bin seed_gre  # optional: load 37 GregMat GRE vocabulary quizzes
cargo run                 # start API on http://localhost:3000
```

Backend configuration is layered; later sources override earlier ones, and
paths are resolved relative to the backend working directory (`backend/` with
the commands above):

1. `config/default.toml` — tracked non-secret defaults (e.g. `host`, `port`).
2. `config/<OOBLECK_ENV>.toml` — loaded when `OOBLECK_ENV` is set; the selected
   file must exist, and the value may contain only letters, digits, `_`, or `-`.
3. `config/local.toml` — optional gitignored local overrides.
4. Environment variables — including those from `backend/.env` — override all
   config files.

Keep secrets (`DATABASE_URL`, `JWT_SECRET`) in `.env` or the process
environment; put only non-secret settings in config files.

The backend validates `JWT_SECRET` at startup: it must be at least 32
characters, or the process refuses to start. The `CHANGE_ME` placeholder in
`backend/.env.example` is deliberately shorter than that, and the root
`.env.example` leaves `JWT_SECRET` blank so Compose fails fast, so copying a
template without editing it fails validation.

Migrations also run automatically on server startup.

### 3. Frontend

```bash
cd frontend
bun install
bun run dev            # http://localhost:5173 (proxies /api to localhost:3000)
```

The frontend calls the API with a relative base (`/api`); during `bun run dev`
the Vite dev server proxies it to `http://localhost:3000`. Override with
`VITE_API_BASE` (e.g. in `frontend/.env`) to target a different origin.

## Docker

The whole stack (PostgreSQL + API + frontend) can run with Docker Compose:

```bash
cp .env.example .env     # root .env, gitignored; fill in POSTGRES_PASSWORD + JWT_SECRET
docker compose up --build      # frontend + API via http://localhost:4000
```

Compose reads secrets from the root `.env` (auto-loaded) — none are hardcoded
in the compose file, and every variable is required: if one is missing,
Compose fails fast with an error.

> Note: the `postgres` image only sets `POSTGRES_PASSWORD` when the `pgdata`
> volume is first created. To rotate the password later, run
> `docker compose down -v` (wipes local data) before changing `.env`.

- `backend/Dockerfile` — multi-stage Rust build; the entrypoint seeds the
  database (idempotent) and starts the API.
- `frontend/Dockerfile` — builds the SvelteKit app with `@sveltejs/adapter-bun`
  and runs a Bun server that serves the SPA and proxies `/api` to the backend
  (single origin, no CORS involved).
- `db` — PostgreSQL 18 with a named volume (`pgdata`) mounted at
  `/var/lib/postgresql` (the 18+ image stores data in `18/docker` inside it),
  health-checked before the backend starts.

The frontend calls the API with a **relative** base (`/api`) by default: during
`bun run dev` the Vite dev server proxies `/api` to `http://localhost:3000`,
and in Docker the frontend Bun server (`frontend/src/hooks.server.ts`) proxies
`/api` to `BACKEND_URL`. Set `VITE_API_BASE` to target a different origin
instead.

## Testing

- **Backend unit/integration:** requires PostgreSQL with a `DATABASE_URL` whose user has
  `CREATEDB` (`#[sqlx::test]` creates an isolated database per DB test), e.g.
  `cd backend && DATABASE_URL=postgres://test:test@localhost:5432/test cargo test --workspace --all-targets`.
  CI runs this against the `postgres` service container.
- **Frontend unit:** `cd frontend && bun run test`
- **API end-to-end (Hurl):** with the stack running (`docker compose up -d --build`),
  run `tests/api/run.sh http://localhost:4000 all`. The `all` suite covers health,
  auth, quiz taking, attempts and access control. Use `tests/api/run.sh <url> smoke`
  for the read-only checks that are safe against staging/production.
- **Browser end-to-end (Playwright):** with the stack running, install the browser once with
  `cd tests/browser && bun install && bunx playwright install chromium`, then run
  `PLAYWRIGHT_BASE_URL=http://localhost:4000 bun run test:browser`. Reports are written to
  `tests/browser/playwright-report/` when `CI=true`. See `tests/README.md` for the suite layout.

CI runs both suites in the `e2e` stage against the freshly built `:$CI_COMMIT_SHA`
images.

## Secrets & Configuration

All secrets live in gitignored `.env` files; only `.env.example` templates are
committed. Never commit a real `.env`, and never bake secrets into images or
tracked files.

| File | Purpose | Gitignored |
| --- | --- | --- |
| `backend/.env` | Local (non-Docker) backend: `DATABASE_URL`, `JWT_SECRET`, `RUST_LOG`, `HOST`, `PORT` | yes |
| `backend/config/default.toml` | Tracked non-secret defaults (e.g. `host`, `port`); loaded first | no — never put secrets here |
| `backend/config/<OOBLECK_ENV>.toml` (optional) | Per-environment overrides selected by `OOBLECK_ENV`; must exist when selected | no — never put secrets here |
| `backend/config/local.toml` (optional) | Local overrides loaded after the environment file and before env vars | yes |
| `.env` (repo root) | Docker Compose: `POSTGRES_*`, `JWT_SECRET` | yes |
| `backend/.env.example` / `.env.example` | Templates to copy from | no |

- Backend config is layered and validated in `backend/src/config.rs`
  (`Config::load`): `config/default.toml`, then `config/<OOBLECK_ENV>.toml` if
  `OOBLECK_ENV` is set, then `config/local.toml`, then environment variables
  (loaded via `dotenvy` locally, injected by Compose in Docker) override those
  values. `Config::from_config_dir` and `Config::from_layers` expose the same
  layering for tests. Bad/missing values fail fast at startup instead of
  surfacing later.
- Keep secrets (`DATABASE_URL`, `JWT_SECRET`) in `.env` or the process
  environment. Tracked `default.toml` currently provides:

  ```toml
  host = "127.0.0.1"
  port = 3000
  ```

- `JWT_SECRET` must be ≥ 32 chars; generate with `openssl rand -base64 48`.
- The frontend has no secrets: `VITE_API_BASE` is a non-secret build-time
  override, the API base defaults to a relative `/api`, and `BACKEND_URL` is a
  non-secret runtime origin used by the frontend proxy.
- Docker images never contain `.env` or local config files (`.env*` and
  `config/local.toml` are excluded via `.dockerignore`, and the backend runtime
  gets its config from Compose `environment`).

## Dev Notes

- The backend sends no CORS headers: the frontend reaches the API through the
  Vite dev proxy or the production SvelteKit proxy, so browser requests are
  always same-origin. Non-browser clients are unaffected.
- JWTs are stored in `localStorage` under the `quiz_auth` key and sent as
  `Authorization: Bearer <token>`.
- Grading is fully server-side: the quiz-fetch endpoint never selects `is_correct`.
- `cargo run --bin seed` is idempotent per-run but will duplicate quizzes if run
  repeatedly; truncate `quizzes` first if you want a clean re-seed.
- `cargo run --bin seed_gre` skips groups whose quiz title already exists, so it
  is safe to re-run. Pass `--reset` to wipe the GRE quizzes (and their attempts)
  and rebuild them from scratch. Word data is embedded from
  `backend/data/gregmat_words.json`, originally sourced from the GregMat
  vocabulary list via the community mirror
  https://github.com/Xatta-Trone/gregmatgrewordsdb.
- Heads-up: `sqlx::migrate!` reads `migrations/` at compile time but cargo does
  not track that dependency. After adding a migration, `touch` the crate sources
  (or `cargo clean -p oobleck-backend`) before re-running a seed binary — the
  Dockerfile already does this.
