---
"@e2e-dev/dom": patch
"@e2e-dev/web": patch
---

Fix `textContent()` and `toHaveText` throwing when a form contains a field named `getAttribute` and a shadow root applies `text-transform` to slotted text.
