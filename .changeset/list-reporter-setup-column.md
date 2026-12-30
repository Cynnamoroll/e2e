---
'e2e': patch
---

Update the `list`, `line`, and `dot` reporters to print setup steps and notices in one labeled column above the tests:

```text
  service  app listening at http://127.0.0.1:51910/
  service  app ready 46ms
```

Each test's `trace.md` is now written as soon as that test finishes. `--reporter` can be repeated, and `--reporter junit --reporter list` runs both.
