# CI Build Stage Review — Remaining Issues

**Date:** 2026-12-19
**Scope:** `.gitlab-ci.yml` build stage: `.docker-build`, `build:backend`, `build:frontend`, `verify-images` (lines 169–267).
**Status:** Open items below. Two blocking issues found during review were fixed in the working tree and are listed under "Already addressed" for context.

---

## Current build-stage flow

```text
release-* branch push
  validate → test → security → build:backend / build:frontend (push :$CI_COMMIT_SHA + :buildcache)
                              → e2e → deploy:preproduction

default branch (after fast-forward merge, same SHA)
  validate → test → security → verify-images (checks both SHA tags exist)
                              → e2e → deploy:production
```

Images are built only on `release-*`, tagged with the commit SHA, and promoted by the default branch without rebuilding.

---

## Already addressed (verify when committing)

1. **`set -x` leaked `REGISTRY_PASSWORD`** — changed to `set -eu` in `.docker-build` (lines 189, 201), so the `printf ... | docker login` trace no longer prints the token.
2. **`docker buildx create` TLS-context error** — `.docker-build` now creates a named `dind-tls` context and unsets `DOCKER_HOST` before `docker context use dind-tls` (lines 191–196). Unsetting `DOCKER_HOST` is essential because `DOCKER_HOST` otherwise forces the implicit `default` context and the original buildx error remains.

---

## Remaining findings

### 1. Registry variable names and sources are inconsistent — Medium/High

**Where:** `.gitlab-ci.yml` lines 198, 251 (`REGISTRY_USERNAME` + `REGISTRY_PASSWORD` + hardcoded `REGISTRY_HOST`/`REGISTRY_IMAGE_PREFIX`) vs lines 287–290 (`REGISTRY_IMAGE` + `REGISTRY_USER` + `REGISTRY_PASSWORD`).

**Problem:**

- Build and `verify-images` authenticate with `REGISTRY_USERNAME`, while `.e2e` authenticates with `REGISTRY_USER`. Unless both variables are defined in GitLab, one half of the pipeline fails.
- The top-level `REGISTRY_IMAGE` variable no longer exists in `.gitlab-ci.yml`. `.e2e` still relies on `$REGISTRY_IMAGE` (lines 287, 291–292, 303–304) from GitLab CI/CD variables or deploy `.env`, while build/verify use the hardcoded `REGISTRY_HOST=ghcr.io` + `REGISTRY_IMAGE_PREFIX=tiny-duckling/oobleck` duplicated in two jobs (lines 185–186, 245–246).
- If `REGISTRY_IMAGE` in GitLab differs from the YAML values, e2e/VPS pull from a different repository than build pushed to.

**Fix:**

- Pick one username variable (`REGISTRY_USER` or `REGISTRY_USERNAME`) and use it in all jobs; update docs and GitLab settings.
- Define registry coordinates once (e.g. global `REGISTRY_IMAGE: ghcr.io/tiny-duckling/oobleck` in YAML, or project CI/CD variable) and derive host/prefix in both build and e2e. Avoid defining the same variable in both YAML and the UI — UI variables override YAML.
- Add short `: "${VAR:?...}"` checks in all jobs (or at least in `verify-images`) for clear failure messages on empty/missing credentials.

---

### 2. Context/TLS cleanup and `.e2e` environment consistency — Medium

**Where:** `.docker-build` lines 181–196; `.e2e` lines 278–284.

**Problem:**

- Only `DOCKER_HOST` is unset after context creation. `DOCKER_TLS_VERIFY` and `DOCKER_CERT_PATH` remain exported; Docker CLI ignores them once the named context is active, but other tooling may still read them. Relying on `docker context use` also leaves `DOCKER_CONTEXT` unset; a runner/project-level `DOCKER_CONTEXT` would override the written config.
- `.docker-build` now defines `DOCKER_HOST`, `DOCKER_TLS_VERIFY`, and `DOCKER_CERT_PATH` explicitly, but `.e2e` only sets `DOCKER_TLS_CERTDIR`. If the runner/project does not inject the other three globally, e2e cannot reach its DinD service.

**Fix:**

```sh
docker context create dind-tls \
  --docker "host=${DOCKER_HOST},ca=${DOCKER_CERT_PATH}/ca.pem,cert=${DOCKER_CERT_PATH}/cert.pem,key=${DOCKER_CERT_PATH}/key.pem"

unset DOCKER_HOST DOCKER_TLS_VERIFY DOCKER_CERT_PATH
export DOCKER_CONTEXT=dind-tls
```

Share the common `DOCKER_*` variables via a YAML anchor/global block or confirm they are defined at project/group level and remove job-local duplicates.

---

### 3. `verify-images` gated on unused `ROLLBACK_SHA` — Medium

**Where:** `.gitlab-ci.yml` line 242.

**Problem:** `ROLLBACK_SHA` is not defined or consumed anywhere else in the repository (rollback on the VPS uses `.last_good_tag`). As written, supplying `ROLLBACK_SHA` as a manual pipeline variable skips `verify-images` on the default branch, and the condition otherwise does nothing.

**Fix:** Remove `&& $ROLLBACK_SHA == null` unless a rollback pipeline that sets/uses it is actually implemented; if kept, document it in the pipeline variables and implement the matching rollback job.

---

### 4. Existing-image short-circuit runs after BuildKit bootstrap — Medium

**Where:** `.gitlab-ci.yml` lines 206–214.

**Problem:** `buildx create` and `buildx inspect --bootstrap` run before `imagetools inspect` checks whether `:$CI_COMMIT_SHA` already exists. Retries on an already-built image still create/boot a BuildKit container, and if bootstrap fails (e.g. another TLS/buildx regression) the retry fails even though no build is needed.

**Fix:** Move the `docker buildx imagetools inspect "$image"` check before `docker buildx create` / `inspect --bootstrap`. Registry login in `before_script` is already sufficient for the check.

---

### 5. Mutable tags and suppressed inspect errors — Medium

**Where:** `.gitlab-ci.yml` lines 213, 259–263.

**Problem:**

- `verify-images` only proves a tag exists. Tags in GHCR are mutable; tag existence does not prove the image was built from this commit or was not overwritten later.
- Both `imagetools inspect` calls redirect stderr to `/dev/null`, so authentication failures, rate limits, or network errors are reported as "Missing or inaccessible image" / treated as "not built yet" instead of surfacing the real cause.
- No image digest is produced or passed to `e2e`/deploy; deploy pulls the mutable `:$CI_COMMIT_SHA` tag.

**Fix:**

- Add `--label org.opencontainers.image.revision=$CI_COMMIT_SHA` (and `--label org.opencontainers.image.source=...`) in `docker buildx build`, then verify the label in `verify-images` via `docker buildx imagetools inspect --format ...`.
- Capture inspect stderr and print it on failure so auth/network errors are distinguishable from missing tags.
- Optionally output the resolved digest (`artifacts:reports:dotenv`) and deploy by digest or pass it to downstream jobs.
- Consider making `:buildcache` tags distinct/cleaned up if registry storage grows.

---

### 6. Floating Docker image tags — Medium

**Where:** `.gitlab-ci.yml` lines 177, 179, 243 (also other stages use moving tags).

**Problem:** `docker:29-cli` and `docker:29-dind` are moving major tags. Docker/Buildx updates can arrive between runs and break the pipeline (the recent TLS-context error is an example). CLI and DinD can also resolve to slightly different patch versions.

**Fix:** Pin matching versions or digests (e.g. `docker:29.x.y-cli` / `docker:29.x.y-dind`, or `@sha256:...`) and update deliberately.

---

### 7. Missing image vulnerability scan and SBOM — Low/Medium

**Where:** build stage (no job); planned in `docs/ci-cd-plan.md` (`trivy-image`, CycloneDX SBOM).

**Problem:** Only `cargo audit` and `npm audit` run before build; the resulting images are never scanned or recorded with an SBOM. Since the current flow pushes during `buildx build`, any post-push scan can only fail the pipeline, not prevent the image from being stored in the registry.

**Fix:** Decide whether to scan after push (gate `e2e`/deploy on the scan job) or restructure to load/scan before pushing. Add a Trivy image scan job and SBOM artifact matching the plan's retention rule.

---

### 8. Operational prerequisite: fast-forward merges — Low

**Where:** `.gitlab-ci.yml` lines 175–176 vs 239–242; already documented in `docs/ci-pipeline-review.md` finding #5.

**Problem:** Default-branch `verify-images` only finds images if the merged commit SHA is identical to the one built on `release-*`. Merge commits, squash merges, or direct pushes to the default branch produce a SHA with no image and fail the build stage (by design, but GitLab does not enforce it).

**Fix:** Ensure the project merge method is set to fast-forward only, document it near the rules, and train/automate release merges accordingly.

---

### 9. Minor maintainability items — Low

- `verify-images` hardcodes `for service in backend frontend` (line 256) while services are separate build jobs. A new service requires updating build jobs, verify list, e2e, and compose. Consider a shared list or `parallel:matrix`.
- Build jobs rely on `docker buildx create --use` and then call `docker buildx build` without an explicit `--builder`; pass `--builder "builder-${CI_JOB_ID}"` for clarity.
- The `docker context create` continuation line (192) is unindented; valid shell but easy to misread.
- `.docker-build`/`verify-images` duplicate the `before_script` login boilerplate; a shared hidden template or YAML anchor would prevent drift.
- Consider whether `interruptible: true` (inherited default) is desired for image builds; a new push cancelling an in-progress push is usually fine, but be aware for release builds.

### 10. ~~DinD startup race: TLS certs and daemon may not be ready~~ — Resolved

`.docker-build` and `.e2e` now wait up to 60 seconds for `/certs/client/{ca,cert,key}.pem` to exist before creating a context or calling the daemon, then wait up to 60 seconds for `docker info` to succeed before proceeding. `.e2e` also now explicitly defines `DOCKER_HOST`, `DOCKER_TLS_VERIFY`, and `DOCKER_CERT_PATH`. `.docker-build` unsets all three env TLS variables and selects `DOCKER_CONTEXT=dind-tls` after copying the certs into the context.

---

## Priority summary

| Priority    | Item                                                        |
| ----------- | ----------------------------------------------------------- |
| High/Medium | #1 Registry variable names and `REGISTRY_IMAGE` consistency |
| Medium      | #2 Context/TLS cleanup and e2e env consistency              |
| Medium      | #3 Unused `ROLLBACK_SHA` gate                               |
| Medium      | #4 Image-exists check after BuildKit bootstrap              |
| Medium      | #5 Mutable tags, swallowed inspect errors, provenance       |
| Medium      | #6 Pin `docker` CLI/DinD image versions                     |
| Low/Medium  | #7 Trivy image scan + SBOM                                  |
| Low         | #8 Enforce/document fast-forward merge requirement          |
| Low         | #9 Minor maintainability cleanup                            |
