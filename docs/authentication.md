# Authentication Module — Oobleck

**Last updated:** 2026-12-22
**Scope:** Backend JWT issuance/verification, password hashing, route protection, frontend auth store and UI, and known limitations.

Related documents: [`config-secrets-review.md`](./config-secrets-review.md), [`Review.md`](./Review.md).

---

## Table of Contents

1. [Overview](#1-overview)
2. [How a Request Authenticates](#2-how-a-request-authenticates)
3. [Backend](#3-backend)
   - [Configuration](#31-configuration)
   - [Token format and signing](#32-token-format-and-signing)
   - [AuthUser extractor](#33-authuser-extractor)
   - [Registration and login endpoints](#34-registration-and-login-endpoints)
   - [Error responses](#35-error-responses)
   - [Database schema](#36-database-schema)
4. [Route Protection](#4-route-protection)
5. [Frontend](#5-frontend)
6. [End-to-End Flows](#6-end-to-end-flows)
7. [Tests](#7-tests)
8. [Known Limitations / Hardening Backlog](#8-known-limitations--hardening-backlog)

---

## 1. Overview

Oobleck uses stateless JWT bearer authentication:

- Passwords are stored as **Argon2id** hashes.
- Login/registration returns a signed **HS256 JWT** valid for **7 days**.
- The frontend stores `{ token, username }` in `localStorage` under the key `quiz_auth` and sends the token as `Authorization: Bearer <token>`.
- Backend handlers opt into protection by taking the `AuthUser` axum extractor.
- **No cookies are used.** There is no server-side session store and no token revocation list.

---

## 2. How a Request Authenticates

```text
Client (frontend/src/lib/api.ts)
  │  Authorization: Bearer <jwt>
  ▼
Axum handler taking `AuthUser`
  │  AuthUser::from_request_parts (backend/src/auth.rs)
  │    1. Read Authorization header
  │    2. Strip "Bearer " prefix
  │    3. verify_token(token, AppState.jwt_secret)
  │       - HS256 signature check
  │       - exp claim check
  ▼
AuthUser { user_id, username }
  │  Handlers parse user_id -> Uuid (401 on failure)
  ▼
SQL queries scoped by user_id
```

On any missing/invalid/expired token, the extractor rejects with `AppError::Unauthorized`, returning HTTP `401` before the handler runs.

---

## 3. Backend

### 3.1 Configuration

`backend/src/config.rs`:

- `Config::load()` layers `config/default.toml`, optional `config/<OOBLECK_ENV>.toml` (when `OOBLECK_ENV` is set; must exist), optional `config/local.toml`, and finally environment variables, and requires `JWT_SECRET`. Values shorter than **32 characters** fail startup with `ConfigError::WeakJwtSecret`; the error suggests `openssl rand -base64 48`.
- `JWT_SECRET`, `DATABASE_URL`, `HOST`, and `PORT` are loaded at startup; `HOST` must be an IP address and `PORT` must be a non-zero `u16`. `HOST` and `PORT` have defaults in `config/default.toml`.
- `AppState { db: PgPool, jwt_secret: String }` is shared with all routes and cloned per request by the extractor.
- The backend sends no CORS headers; the frontend always reaches `/api` same-origin through the dev/production proxy.

### 3.2 Token format and signing

`backend/src/auth.rs`:

```rust
pub struct Claims {
    pub sub: String,      // user id (UUID)
    pub username: String,
    pub exp: i64,         // now + 7 * 24 * 3600 seconds
}
```

- `create_token(user_id, username, secret)` signs with `jsonwebtoken` using `Header::default()` (HS256) and `EncodingKey::from_secret`.
- `verify_token(token, secret)` decodes with `Validation::default()` (checks signature and `exp`) and returns `Option<Claims>`.
- TTL is hardcoded to 7 days (`7 * 24 * 3600`).
- There are no `iss`, `aud`, `iat`, or `nbf` claims.

### 3.3 `AuthUser` extractor

`backend/src/auth.rs` implements `FromRequestParts<AppState>` for:

```rust
pub struct AuthUser {
    pub user_id: String,   // from claims.sub
    #[allow(dead_code)]
    pub username: String,
}
```

Behavior:

| Condition | Error |
| --- | --- |
| Missing `Authorization` header | `401` `"missing token"` |
| Header lacks `Bearer ` prefix | `401` `"invalid token format"` |
| Bad signature / malformed / expired token | `401` `"invalid or expired token"` |

Handlers receive the claims already verified. Routes that need the UUID call `Uuid::parse_str(&user_id)` and return `401 "invalid token subject"` if parsing fails.

### 3.4 Registration and login endpoints

`backend/src/routes/auth.rs`:

**Password hashing**
- `hash_password`: `Argon2::default()` (Argon2id) with a fresh `SaltString::generate(&mut OsRng)` salt; returns PHC-encoded hash.
- `verify_password`: parses the stored PHC hash and verifies the plaintext; malformed or mismatched hashes return `false`.

**Validation** (`validate_credentials`)
- Username length: 3–32 characters (byte length via `.len()`).
- Password length: ≥ 6 characters (no upper bound).

**`POST /api/auth/register`**
1. Validate credentials.
2. Hash password.
3. `SELECT COUNT(*) FROM users WHERE username = $1` — if > 0, return `409 Conflict "username already taken"`.
4. `INSERT INTO users (username, password_hash) ... RETURNING id::text`.
5. Create JWT and return `201 Created` with `{ token, username }` (auto-login).

**`POST /api/auth/login`**
1. Look up `(id, password_hash)` by username. Unknown user → `401 "invalid username or password"`.
2. Verify password. Mismatch → same `401 "invalid username or password"`.
3. Create JWT and return `200 OK` with `{ token, username }`.

Both responses use:

```json
{ "token": "<jwt>", "username": "<username>" }
```

(There is no `/api/auth/me` or logout endpoint; identity comes from the token claims and logout is client-side.)

### 3.5 Error responses

`backend/src/error.rs` → `AppError::into_response`:

| Variant | Status | Body |
| --- | --- | --- |
| `BadRequest` | 400 | `{ "error": "<message>" }` |
| `Unauthorized` | 401 | `{ "error": "<message>" }` |
| `NotFound` | 404 | `{ "error": "<message>" }` |
| `Conflict` | 409 | `{ "error": "<message>" }` |
| `Internal` | 500 | `{ "error": "<message>" }` |

SQLx errors and JWT creation failures are logged server-side and converted to a generic `500 "internal server error"`; creating a token failure uses `"failed to create token"`.

### 3.6 Database schema

`backend/migrations/0001_init.sql`:

```sql
CREATE TABLE IF NOT EXISTS users (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    username TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
```

Owned resources reference `users(id)` (e.g. `attempts.user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE`).

---

## 4. Route Protection

`backend/src/lib.rs` defines the router:

| Endpoint | Auth |
| --- | --- |
| `GET /api/health` | Public |
| `POST /api/auth/register` | Public |
| `POST /api/auth/login` | Public |
| `GET /api/quizzes` | Public |
| `POST /api/quizzes/generate` | Protected (`AuthUser`) |
| `GET /api/quizzes/{id}` | Protected (`AuthUser`) |
| `POST /api/quizzes/{id}/attempt` | Protected (`AuthUser`) |
| `POST /api/quizzes/{id}/submit` | Protected (`AuthUser`) |
| `GET /api/me/history` | Protected (`AuthUser`) |
| `GET /api/attempts/{id}` | Protected (`AuthUser`) |

Protected handlers pass `user_id` into queries to scope data to the caller. `get_attempt` returns `404` for both missing attempts and attempts owned by another user so attempt IDs are not enumerable across users.

---

## 5. Frontend

### API client (`frontend/src/lib/api.ts`)

- `API_BASE` comes from `VITE_API_BASE` (default `''`, so relative `/api` paths go through Vite's dev proxy or the frontend Bun server proxy).
- `request<T>()` sets `Content-Type: application/json` when a body exists and `Authorization: Bearer <token>` when a `token` option is supplied.
- Non-2xx responses parse `{ error }` and throw `ApiError(status, message)`.
- Auth methods: `api.register(username, password)`, `api.login(username, password)`.
- Protected methods require the caller to pass the token explicitly: `getQuiz`, `submitQuiz`, `startQuizAttempt`, `generateQuiz`, `myHistory`, `getAttempt`.

### Auth store (`frontend/src/lib/auth.svelte.ts`)

A singleton `AuthStore` (`export const auth = new AuthStore()`) using Svelte 5 runes:

- State: `token: string | null`, `username: string | null`.
- `isLoggedIn` getter: `token !== null`.
- On construction, `load()` reads `localStorage["quiz_auth"]` (guarded for SSR and JSON parse errors) and hydrates state.
- `setAuth(token, username)` — updates state and persists `{ token, username }` as JSON.
- `logout()` — clears state and removes the key (no server call; token remains valid until expiry).
- `login(username, password)` / `register(username, password)` — call the API client and `setAuth` with the response.

**Storage key:** `quiz_auth`.

### UI

- `frontend/src/routes/login/+page.svelte`
  - Form calls `auth.login`, redirects to `/` on success, shows `err.message` on failure, disables submit while busy.
  - `autocomplete="username"` / `"current-password"`.
- `frontend/src/routes/register/+page.svelte`
  - Form calls `auth.register`, redirects to `/` on success.
  - Client-side `minlength`/`maxlength` (`3–32` username, `minlength=6` password) mirror the server rules.
- `frontend/src/routes/+layout.svelte`
  - Nav bar switches on `auth.isLoggedIn`: shows "My History", `Hi, {auth.username}`, and a Log out button (`auth.logout()`), or Log in / Register links.
  - There is no route-level guard/middleware; protected pages are expected to rely on API `401`s or check `auth.isLoggedIn` themselves.

---

## 6. End-to-End Flows

### Register
1. User submits `/register` → `auth.register()` → `POST /api/auth/register`.
2. Backend validates, hashes password, inserts user, signs JWT, returns `201 { token, username }`.
3. Frontend calls `setAuth`, persisting credentials in `localStorage`, and navigates to `/`.

### Login
1. User submits `/login` → `auth.login()` → `POST /api/auth/login`.
2. Backend verifies Argon2 hash, signs JWT, returns `200 { token, username }`.
3. Frontend persists credentials and navigates to `/`.

### Authenticated request
1. Page/component calls e.g. `api.myHistory(auth.token)`.
2. `request()` attaches `Authorization: Bearer <token>`.
3. `AuthUser` verifies JWT; handler parses `user_id` and queries scoped data.

### Logout
1. User clicks Log out → `auth.logout()`.
2. State cleared and `quiz_auth` removed from `localStorage`.
3. No backend invalidation; the old JWT works until it expires.

---

## 7. Tests

- `frontend/src/lib/auth.test.ts` (Vitest, mocked `localStorage`): covers empty-storage state, `setAuth` persistence, `logout` cleanup, and `login`/`register` state updates via mocked `api`.
- Backend integration tests (`backend/tests/`) obtain tokens via `auth::create_token` / the shared test helpers rather than exercising `/api/auth/*` endpoints directly.

---

## 8. Known Limitations / Hardening Backlog

Also noted in [`config-secrets-review.md`](./config-secrets-review.md):

- **No rate limiting** or lockout on login/register; no brute-force protection at the app layer.
- **Login timing** differs for unknown usernames (no dummy Argon2 verification), allowing user enumeration via timing even though error messages are identical.
- **Token lifetime** is a hardcoded 7 days with no refresh/rotation; no `iss`/`aud` claims.
- **Logout is client-side only**; there is no revocation mechanism (stolen tokens remain valid until expiry).
- **Storage is `localStorage`**, which is readable by any XSS payload; an `HttpOnly; Secure; SameSite` cookie or short-lived access + refresh tokens are alternatives.
- **No global `401` handling** in the frontend; expired tokens surface as page-level errors rather than clearing auth and redirecting to login.
- **Validation gaps:** no maximum password length; usernames are not restricted to a character set (length is measured in bytes, not characters); no password confirmation or strength checks beyond length 6.
- **No dedicated backend tests** for the auth HTTP endpoints themselves (validation, duplicate username, wrong password, expired/tampered tokens).
