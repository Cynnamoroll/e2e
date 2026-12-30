---
'e2e': minor
---

**Breaking:** Add `level` and `source` to `notice` events, and drop the service name, filter name, and `warning:` prefix from `message`.

#### Migration

```diff
  onEvent(event) {
    if (event.type !== 'notice') return;
-   if (event.message.startsWith('warning: ')) warnings.push(event.message);
-   if (event.message.startsWith('service "app": ')) appLines.push(event.message);
+   if (event.level === 'warning') warnings.push(event.message);
+   if (event.source.kind === 'service' && event.source.name === 'app') appLines.push(event.message);
  },
```

See [Notices](https://e2e.com/docs/reference/reporters#notices).
