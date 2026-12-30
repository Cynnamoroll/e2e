---
'e2e': patch
'@e2e-dev/core': patch
'@e2e-dev/web': patch
'@e2e-dev/electron': patch
---

Add `app.logs` and `app.errors` to read console output and uncaught errors on web and Electron, and `screen.logs` and `screen.errors` for one tab or window.

```ts
const logs = app.logs.watch();
await screen.getByRole('button', 'Place order').tap();
await expect(screen.getByText('Order placed')).toBeVisible();

expect(await app.errors.snapshot()).toEqual([]);
expect((await logs.snapshot()).filter((entry) => entry.level === 'error')).toEqual([]);
```

`subscribe(listener)` calls back for each entry as it arrives. On Electron, the logs include the main process. A kept trace also saves them, redacted, as [log files](https://e2e.com/docs/reference/config#app-log-files). See [`app.logs`](https://e2e.com/docs/reference/app#logs).
