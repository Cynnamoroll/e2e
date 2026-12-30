---
'e2e': patch
---

Fix smaller problems in the CLI:

- `e2e run <file>` works when another file names a target or agent the config does not define.
- `e2e run` stops with `INVALID_CONFIG` instead of deleting tests inside its own output directories.
- `--last-failed` no longer ignores an unhandled rejection, or stays failed because of a target you removed.
- `e2e cache clear` continues after a file it cannot delete.
- `e2e explore` redacts secrets in its report, and prints valid JSON when the config logs.
- Bun projects get `bunx e2e` in suggested commands.
- The package includes `CHANGELOG.md`, so you can read breaking changes locally.
