---
'e2e': patch
'@e2e-dev/core': patch
---

Add `attempt-started` and `attempt-finished` reporter events, and pass `artifact.file` and a `signal` with a 5-minute limit to `artifacts.store`.

`artifact.bytes` is deprecated. After a second Ctrl-C, reporters get 5 seconds to finish. See [Reporters](https://e2e.com/docs/reference/reporters).
