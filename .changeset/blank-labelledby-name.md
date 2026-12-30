---
'@e2e-dev/dom': patch
'@e2e-dev/web': patch
'@e2e-dev/electron': patch
---

Fix `getByRole()` and `toHaveAccessibleName()` reading an empty name when every `aria-labelledby` target holds only whitespace. The name now comes from `aria-label` or the element's content, as Chromium and Playwright compute it.
