---
'e2e': patch
'@e2e-dev/core': patch
---

Add console errors, uncaught exceptions, and failed requests to what `e2e explore` checks, so it reports problems the screen hides.

The new `read_app_log` tool name is reserved, so rename a project tool that uses it. See [Errors the screen hides](https://e2e.com/docs/explore#errors-the-screen-hides).
