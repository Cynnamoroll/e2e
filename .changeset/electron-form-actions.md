---
'@e2e-dev/electron': patch
---

Fix form actions in Electron apps to behave as on the web:

- `fill()`, `check()`, and `selectOption()` work through a `<label>` and on custom elements.
- `check()` leaves a box alone when it reaches the wanted state while waiting, and fails when the app puts it back.
- `setInputFiles()` accepts folders. A file from memory has no disk path in the app.
- `selectOption()` matches labels with nonbreaking spaces and refuses disabled options.
- `fill()` refuses a non-numeric value on a range input.
- `pressSequentially()` types at the end of a prefilled field.
- Actions work in forms with fields named after DOM properties, such as `parentElement`.
