---
'e2e': patch
---

Fix the types of `toBeGreaterThan`, `toBeGreaterThanOrEqual`, `toBeLessThan`, and `toBeLessThanOrEqual` so they accept a bigint bound, as in `expect(10n).toBeGreaterThan(5n)`, which the matchers already accepted at run time.
