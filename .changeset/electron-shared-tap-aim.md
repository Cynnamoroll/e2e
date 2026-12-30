---
'@e2e-dev/dom': patch
'@e2e-dev/electron': patch
---

Fix `tap()`, `hover()`, `check()`, and `dragTo()` on Electron failing with `ACTION_FAILED` ("another element would receive the click") where the web engine acts.

This happened when the element was wider or taller than a clipping container, when a fixed or sticky panel covered the centred scroll position, when a web component button showed slotted text, and when the located label inside a button ignores the pointer.
