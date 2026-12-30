---
'@e2e-dev/mobile-experimental': patch
---

Fix actions on a control that never stops moving, such as a button that glides back and forth or a text field that is pushed up and down, failing with `the element never stopped moving`. Once it has moved steadily for a second, the action goes to where the control is heading. `doubleTap()` and `tap({ count })` with more than one tap still wait for the control to hold still.
