---
'e2e': minor
---

**Breaking:** Record network requests per step in `report.json` and `trace.md`, as a new step event with `kind: 'network'`.

#### Migration

Update pinned copies of `report-v1.schema.json`, and handle the new kind in exhaustive switches:

```diff
  switch (event.kind) {
    case 'navigation':
      return renderNavigation(event);
+   case 'network':
+     return renderNetwork(event);
  }
```

See [Debugging](https://e2e.com/docs/debugging).
