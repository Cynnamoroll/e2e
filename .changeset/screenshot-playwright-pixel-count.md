---
'e2e': patch
'@e2e-dev/core': patch
---

Fix `toHaveScreenshot`:

- Count different pixels the same way as Playwright, so its `threshold` and `maxDiffPixels` values carry over.
- Compare the whole element when it is taller than the viewport, and scroll it into view again when the page shifts.
- Cover a masked element that is hidden but still takes space.
- Give tests whose titles differ only in symbols, such as `theme C` and `theme C++`, separate files when the screenshot has no name.
