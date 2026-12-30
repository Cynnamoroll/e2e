---
'e2e': minor
---

**Breaking:** Start independent `services` in parallel instead of one at a time in key order.

#### Migration

List a service that must be ready first in `needs`:

```diff
  services: {
    db,
    api: server({
      executable: 'node',
      args: ['server.mjs'],
      port: 3000,
+     needs: { db },
    }),
  },
```

See [Use a service in another service](https://e2e.com/docs/services#use-a-service-in-another-service).
