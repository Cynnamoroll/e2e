---
'@e2e-dev/electron': patch
---

Fix `Escape` not cancelling an HTML drag that `screen.mouse` holds. The page now gets `dragend` and no `keydown`, and `up` drops nothing, as on web.
