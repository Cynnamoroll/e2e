---
'e2e': patch
'@e2e-dev/core': patch
---

Add the `launch` fixture to open more users, or another configured target, in the same test.

```ts
test('approves the login', { targets: ['web'] }, async ({ screen, launch }) => {
  const phone = await launch({ name: 'phone', target: 'ios' });
  await screen.navigate('/login');
  await phone.app.open();
  await phone.screen.getByRole('button', 'Approve').tap();
  await expect(screen.getByText('Welcome')).toBeVisible();
});
```

Each client has its own `screen`, `agent`, storage, video, and recordings, and its steps appear in the test's report. Pass `session` to start signed in. See [launch](https://e2e.com/docs/reference/context#launch).
