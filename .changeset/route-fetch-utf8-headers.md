---
'@e2e-dev/web': patch
---

Fix `route.fetch()` failing when the page sends a cookie or header with characters such as `東京`, and garbling non-ASCII response headers and cookies such as `name=José`.
