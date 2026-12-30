---
'@e2e-dev/electron': patch
---

Fix `context.waitForDownload()` waiting for its whole timeout when a download is cancelled or the server answers with an error, and failing on very long file names.
