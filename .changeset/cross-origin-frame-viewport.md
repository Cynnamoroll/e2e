---
'@e2e-dev/dom': patch
'@e2e-dev/web': patch
---

Fix `toBeInViewport()` on Firefox passing for an element in a cross-origin iframe that is below the fold, or that an `overflow: hidden` box around the iframe clips. The check now counts where the iframe sits in the page on every browser.
