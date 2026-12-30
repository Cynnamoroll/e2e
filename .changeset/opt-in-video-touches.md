---
'@e2e-dev/mobile': minor
---

**Breaking:** Turn off touch markers in mobile videos by default.

#### Migration

```diff
  mobile({
    platform: 'ios',
    app: { bundleId: 'com.example.app' },
+   videoTouches: true,
  })
```
