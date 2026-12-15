# CI Pipeline Review — Stage & Job Ordering

**Date:** 2026-12-15
**Scope:** `.gitlab-ci.yml` stage order, `needs` dependencies, deploy/rollback job ordering, and tag-rule consistency.
**Status:** Open review items. Findings #1 and #3 resolved 2026-12-15.

---

## Current effective execution order

```text
validate (validate-backend, validate-frontend,
          validate-docker:hadolint, validate-docker:compose)
   ├── test     (backend-test, frontend-test)      ─┐
   └── security (cargo-audit ← validate-backend,   ─┴──► build (backend, frontend)
                 npm-audit    ← validate-frontend)           │
                                                            ▼
                                                     e2e (hurl, playwright)
                                                            │
                                                            ▼
                                                 deploy (preprod on release-*,
                                                         prod on default)
```

`build:*` has no `needs`, so it waits for both `test` and `security`. `deploy` waits for `e2e` via stage ordering. The main path is functionally sound; the findings below are ordering/robustness improvements.

---

## Findings

### 1. ~~Dead tag rules (rules inconsistency)~~ — Resolved

Tag-based releases are no longer used. Removed:

- The tag workflow rule from `workflow.rules`
- The `CI_COMMIT_TAG` image-tag conditionals from `build:backend` and `build:frontend`
- The tag rules from `deploy:production` and `rollback:production`

### 2. `rollback:production` can be blocked by earlier failures

- `rollback:production` is in the `deploy` stage with no `needs`.
- **Impact:** It only becomes available after `validate`, `test`, `security`, `build`, and `e2e` pass. If the current pipeline fails before `deploy` (the most likely time a rollback is needed), the manual rollback job can be blocked.
- **Fix:** Give `rollback:production` `needs: []` so the manual job is immediately playable regardless of earlier stages, or move it to an early stage. `resource_group: production` already prevents overlap with `deploy:production`.

### 3. ~~Security `needs` lists are duplicated and brittle~~ — Resolved

- Validation jobs are grouped into `validate-backend` (fmt + clippy), `validate-frontend`, and the Docker validation jobs (`validate-docker:hadolint`, `validate-docker:compose`).
- Security jobs now depend only on what they audit:
  - `cargo-audit` → `validate-backend`
  - `npm-audit` → `validate-frontend`
- The artificial cross-dependencies (e.g. `cargo-audit` waiting on `validate-frontend`) are gone, and each security job has a single clear dependency instead of a duplicated five-job list.

### 4. No post-deploy smoke jobs

- `deploy:preproduction` and `deploy:production` only run `curl /api/health` inside the deploy job.
- **Impact:** The new Hurl `smoke` suite is not wired into the deploy flow; staging/production verification beyond a single health endpoint is manual.
- **Fix:** Add `smoke:preproduction` / `smoke:production` jobs in the `deploy` stage with `needs: [deploy:preproduction]` / `needs: [deploy:production]`, running `tests/hurl/smoke.hurl` against the environment URL and publishing JUnit results. (Current workaround: `tests/hurl/run.sh <url> smoke`.)

### 5. Production deploys a newly built default-branch SHA, not the pre-production SHA

- `deploy:production` uses `$CI_COMMIT_SHA` from the default-branch pipeline, which rebuilds images in `build` and runs `e2e` again.
- **Impact:** This does not strictly follow the "build once, promote everywhere" goal: the exact image verified on pre-production is not necessarily the image deployed to production if the default-branch SHA differs (e.g. merge commits) or was rebuilt.
- **Fix:** Promote the image tag verified on the release branch (deploy the release branch SHA directly on merge), or explicitly pass/record the verified SHA and skip rebuilding for production.

### 6. Minor efficiency and duplication

- ~~`fmt` installs both `rustfmt` and `clippy` but only uses `rustfmt`.~~ Resolved: backend validation is now one `validate-backend` job installing both components once.
- `e2e` runs `hurl` and `playwright` in parallel, and each job starts its own full Docker Compose stack (DinD + DB + backend + frontend), doubling startup/pull overhead.
- **Fix:** Optionally combine Hurl and Playwright into one job sharing a single compose stack if runner capacity is limited; keep them separate if clearer failure reporting/parallelism is preferred.

---

## Priority summary

| Priority | Item                                     |
| -------- | ---------------------------------------- |
| High     | #2 `rollback:production` availability    |
| High     | #5 Production image promotion vs rebuild |
| Medium   | #4 Post-deploy smoke jobs                |
| Low      | #6 Minor efficiency/duplication          |
