# CI Pipeline Review — Stage & Job Ordering

**Date:** 2026-12-15
**Scope:** `.gitlab-ci.yml` stage order, `needs` dependencies, deploy/rollback job ordering, and tag-rule consistency.
**Status:** Open review items (#4, #6). Findings #1, #2, #3, and #5 resolved 2026-12-15.

---

## Current effective execution order

```text
validate (validate-backend, validate-frontend,
          validate-dockerfiles, validate-compose, validate-shell)
   ├── test     (test-backend, test-frontend)      ─┐
   └── security (cargo-audit ← validate-backend,   ─┴──► build (release-* only)
                 npm-audit    ← validate-frontend)           │
                                                            ▼
                                                     e2e (hurl, playwright)
                                                            │
                                                            ▼
                                                 deploy (preprod on release-*,
                                                         prod on default)
```

`build:*` has no `needs`, so it waits for both `test` and `security`. `deploy` waits for `e2e` via stage ordering. On the default branch, `build:*` is skipped and `deploy:production` promotes the `:$CI_COMMIT_SHA` image built on the release branch; this requires fast-forward merges of `release-*` into the default branch so the commit SHA is unchanged. If the SHA differs, `e2e`/deploy fail on the missing tag instead of deploying an unverified image. The findings below are ordering/robustness improvements.

---

## Findings

### 1. ~~Dead tag rules (rules inconsistency)~~ — Resolved

Tag-based releases are no longer used. Removed:

- The tag workflow rule from `workflow.rules`
- The `CI_COMMIT_TAG` image-tag conditionals from `build:backend` and `build:frontend`
- The tag rules from `deploy:production` and `rollback:production`

### 2. ~~`rollback:production` can be blocked by earlier failures~~ — Resolved

`rollback:production` now has `needs: []`, so the manual job is immediately playable regardless of earlier stages. `resource_group: production` still prevents overlap with `deploy:production`.

### 3. ~~Security `needs` lists are duplicated and brittle~~ — Resolved

- Validation jobs are grouped into `validate-backend` (fmt + clippy), `validate-frontend`, and the Docker/shell validation jobs (`validate-dockerfiles`, `validate-compose`, `validate-shell`).
- Security jobs now depend only on what they audit:
  - `cargo-audit` → `validate-backend`
  - `npm-audit` → `validate-frontend`
- The artificial cross-dependencies (e.g. `cargo-audit` waiting on `validate-frontend`) are gone, and each security job has a single clear dependency instead of a duplicated five-job list.

### 4. No post-deploy smoke jobs

- `deploy:preproduction` and `deploy:production` only run `curl /api/health` inside the deploy job.
- **Impact:** The new Hurl `smoke` suite is not wired into the deploy flow; staging/production verification beyond a single health endpoint is manual.
- **Fix:** Add `smoke:preproduction` / `smoke:production` jobs in the `deploy` stage with `needs: [deploy:preproduction]` / `needs: [deploy:production]`, running `tests/hurl/smoke.hurl` against the environment URL and publishing JUnit results. (Current workaround: `tests/hurl/run.sh <url> smoke`.)

### 5. ~~Production deploys a newly built default-branch SHA, not the pre-production SHA~~ — Resolved

- `build:backend` and `build:frontend` now run only on `release-*` pipelines and push the immutable `:$CI_COMMIT_SHA` image tags. The `:latest` tag was removed since the default branch no longer builds.
- The default-branch pipeline skips building and promotes the same `:$CI_COMMIT_SHA` tag verified on pre-production through `deploy:production`.
- **Requirement:** Configure the GitLab project to use **fast-forward merge** when merging `release-*` into the default branch (merge commits and squash merges create a new SHA). If the SHA differs, `e2e`/`deploy:production` fail on the missing image tag rather than deploying an unverified or rebuilt image.

### 6. Minor efficiency and duplication

- ~~`fmt` installs both `rustfmt` and `clippy` but only uses `rustfmt`.~~ Resolved: backend validation is now one `validate-backend` job installing both components once.
- `e2e` runs `hurl` and `playwright` in parallel, and each job starts its own full Docker Compose stack (DinD + DB + backend + frontend), doubling startup/pull overhead.
- **Fix:** Optionally combine Hurl and Playwright into one job sharing a single compose stack if runner capacity is limited; keep them separate if clearer failure reporting/parallelism is preferred.

---

## Priority summary

| Priority | Item                            |
| -------- | ------------------------------- |
| Medium   | #4 Post-deploy smoke jobs       |
| Low      | #6 Minor efficiency/duplication |
