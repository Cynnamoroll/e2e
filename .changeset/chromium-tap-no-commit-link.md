---
'@e2e-dev/web': patch
---

Fix `tap` and other actions on Chromium waiting out the whole timeout when the page is still loading and the link starts a download, answers 204, or opens an external app such as `mailto:`.
