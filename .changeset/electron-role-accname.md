---
'@e2e-dev/electron': minor
---

**Breaking:** Read roles, accessible names, text, and states in Electron apps the same way as `web()` and Playwright.

A list item, `status`, or `alert` no longer takes its text as its name, and a bare `contenteditable` element is no longer a `textbox`.

#### Migration

```diff
- screen.getByRole('listitem', 'Row text')
- screen.getByRole('textbox') // <div contenteditable>
+ screen.getByRole('listitem').filter({ hasText: 'Row text' })
+ screen.locator('[contenteditable]') // or add role="textbox" in the app
```
