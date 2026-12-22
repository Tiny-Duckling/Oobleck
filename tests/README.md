# Tests

Cross-stack end-to-end suites. Unit and integration tests stay next to the
code they cover (`backend/tests`, `frontend/src/**/*.test.ts`). Each suite owns
its runner, dependencies and reports so new suites can use whatever tooling
fits.

| Suite | Directory | Tool | Run |
| --- | --- | --- | --- |
| API | `api/` | Hurl | `tests/api/run.sh [base-url] [smoke\|all]` |
| Browser | `browser/` | Playwright | `cd tests/browser && bun install && bun run test:browser` |

Browser tests need the stack running and the Chromium browser installed once
with `cd tests/browser && bunx playwright install chromium`. Set
`PLAYWRIGHT_BASE_URL` to target a non-default origin. With `CI=true`, HTML and
JUnit reports are written to `tests/browser/playwright-report/`.

Add future cross-stack suites as sibling directories (`load/`, `contract/`, ...).

The API suite's read-only `smoke` mode is safe to run against pre-production
and production.
