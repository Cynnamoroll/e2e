---
'e2e': minor
'@e2e-dev/core': minor
'@e2e-dev/web': minor
'@e2e-dev/electron': minor
'@e2e-dev/mobile': minor
'@e2e-dev/desktop': minor
---

**Breaking:** Stop painting password fields black in screenshots, and stop refusing screenshots with `POLICY_DENIED` when a field can't be covered.

Reports, `toHaveScreenshot`, MCP sessions, and images sent to your model provider now show a password field as the app draws it, usually as dots. Text snapshots still leave its value out. Electron screenshots also show embedded frames instead of black boxes.

#### Migration

Update the stored screenshots that show a password field with `e2e run --update-snapshots`, or mask the field yourself:

```diff
- await expect(screen).toHaveScreenshot('sign-in.png');
+ await expect(screen).toHaveScreenshot('sign-in.png', {
+   mask: [screen.getByLabel('Password')],
+ });
```

Reports and `artifacts.store` now label screenshots `redaction: 'incomplete'`, so a store that keeps only `complete` artifacts skips them. See [Screenshots after a secret fill](https://e2e.com/docs/reference/security#screenshots-after-a-secret-fill).
