---
'@e2e-dev/dom': patch
'@e2e-dev/web': patch
---

Fix `focus()` and `press()` on a part of a contenteditable editor that already has focus. They moved focus out of the editor, so a pressed key reached nothing.
