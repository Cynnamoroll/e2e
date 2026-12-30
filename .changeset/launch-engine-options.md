---
'@e2e-dev/web': patch
---

Add `web({ dedicatedProcess: true })` to give each client its own local browser process. By default, clients share the browser and keep separate cookies and storage.

```ts
const bob = await launch({ name: 'bob', overrides: { dedicatedProcess: true } });
```

See [dedicatedProcess](https://e2e.com/docs/reference/web#dedicatedprocess).
