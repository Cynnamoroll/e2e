---
"e2e": patch
---

Fix `--since-last-run` and `--changed-since` in a git hook of a linked worktree.

From a project in a subdirectory, `--since-last-run` skipped tests after an edit elsewhere in the repository.
