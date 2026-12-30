---
'@e2e-dev/mobile-experimental': patch
---

Fix `fill()` refusing `sensitive` text and password fields with `UNSUPPORTED_CAPABILITY` on `apksim:` devices, and failing on text longer than a field's `maxLength`.

A fill now sets the text inside the app, where apksim logs nothing. A field that refuses text set that way still gets it typed through apksim, which can write it to its crash report. `sensitive` text and password fields never go that way.
