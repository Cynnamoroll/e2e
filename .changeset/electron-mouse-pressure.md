---
'@e2e-dev/electron': patch
---

Fix mouse input reporting pointer pressure 0 while a button is held. `screen.mouse`, `click()`, `tap()`, and other mouse gestures now report pressure 0.5 while pressed, as on web, so drawing surfaces that check pressure see the stroke.
