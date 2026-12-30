---
'e2e': patch
'@e2e-dev/core': patch
---

Fix locators and waits:

- Reads and assertions stop at their deadline instead of checking once more after it.
- An assertion on a locator inside a missing frame keeps waiting and fails with `ASSERTION_FAILED`, so `expect.soft` keeps it.
- `expect.soft(locator)` continues the test when the locator matches more than one element.
- `getByRole(role, { expanded: false })` no longer matches a control that cannot expand on Electron, desktop, and mobile.
- `fill()` fails with `INVALID_ARGUMENT` when the value is not a string, such as an unset `process.env.PASSWORD`.
- `getAttribute()` and `toHaveAttribute()` work on password fields, except for `value`, and ignore the letter case of HTML attribute names.
- Agent screenshots and `vision` work on apps opened from a `file:` URL.
