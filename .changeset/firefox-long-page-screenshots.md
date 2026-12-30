---
'@e2e-dev/web': patch
---

Fix `toHaveScreenshot` of an element taller than the viewport failing with "the engine returned no screenshot" on a long page in Firefox and WebKit. It now compares the element's part inside the viewport, and `screen.screenshot({ fullPage: true })` on such a page fails with `UNSUPPORTED_CAPABILITY` and names the limit.
