---
'@e2e-dev/mobile': minor
---

**Breaking:** Fail in CI with `INVALID_CONFIG` when more booted devices match a mobile target than the run has workers, instead of picking one.

#### Migration

Name the device in jobs that boot several:

```diff
- npx e2e run --target ios
+ npx e2e run --target ios --device "$SIMULATOR_UDID"
```

You can also set `device` on `mobile()` or `E2E_DEVICE`. Local runs print the ID of each device they pick.
