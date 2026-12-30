---
'e2e': patch
---

Add `--selection` to `e2e list` and `e2e run`, so CI can pass in the test files it picked.

```sh
echo '{"include":["tests/login.e2e.ts"]}' > selection.json
npx e2e run --selection selection.json
```

`run()` in `e2e/runner` now takes every selection option of `list()`, such as `targets`, `tags`, and `shard`. See [Use a selection from CI](https://e2e.com/docs/filters#use-a-selection-from-ci).
