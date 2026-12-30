---
'e2e': minor
'@e2e-dev/core': minor
---

**Breaking:** Fail `agent.act()` with `REPLAY_MISSING` (exit code 2) under `--strict-cache` or `cache.strict` when a recording is missing or incomplete, instead of calling the model.

#### Migration

Record every `agent.act()` step before a strict run, or run tests without recordings separately:

```diff
- npx e2e run --strict-cache
+ npx e2e run --strict-cache --exclude-tag live
+ npx e2e run --tag live
```

`agent.assert`, `agent.waitFor`, `agent.extract`, `e2e explore`, and `e2e mcp` still call models. See [Fail on a stale recording](https://e2e.com/docs/cache#fail-on-a-stale-recording).
