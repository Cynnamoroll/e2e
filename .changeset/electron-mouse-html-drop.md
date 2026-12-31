---
'@e2e-dev/electron': patch
---

Fix `screen.mouse` dropping nothing when one `move` carries an HTML drag onto a drop zone. `up` now drops there, as on web.
