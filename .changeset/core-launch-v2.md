---
'@e2e-dev/core': minor
---

**Breaking:** Return one isolated context from `launch()` instead of a host with sessions, and take the app in the engine call.

#### Migration

```diff
- import { launch } from '@e2e-dev/core';
+ import { launch, secrets } from '@e2e-dev/core';
  import { web } from '@e2e-dev/web/engine';

- await using host = await launch(web(), { app: { url }, secrets: { PASSWORD } });
- await using session = await host.newSession();
- await session.app.open('/login');
- await session.screen.getByLabel('Password').fill(host.secret('PASSWORD'));
+ await using context = await launch(web({ app: { url } }), { secrets: { PASSWORD } });
+ await context.screen.navigate('/login');
+ await context.screen.getByLabel('Password').fill(secrets.get('PASSWORD'));
```

To share one browser between users, prepare the engine once:

```ts
await using browser = prepare(web({ app: { url } }));
await using alice = await launch(browser, { name: 'alice' });
await using bob = await launch(browser, { name: 'bob', overrides: { locale: 'pl-PL' } });
```

| Removed | Use |
| --- | --- |
| `createAgent(session, { model, cache })` | `launch(engine, { agents: { default: { model } }, cache })`, then `context.agent` |
| `act({ cacheKey })` | the context's name: `launch(engine, { name })` |
| `session.saveState()`, `newSession({ state })` | `context.storage.get()`, `launch(engine, { storage })` |
| `SessionState.export({ key })` and `SessionState.import()` | the plain `Blob` from `storage.get()`. Encrypt it yourself before you write it anywhere. |
| `session.setDefaultTimeout()` | `launch(engine, { timeout })` |
| `launch({ onNotice })` | `launch(engine, { onEvent })`, for events with `type: 'notice'` |
| `launch({ env })` | `process.env` |
| `launch({ handleSignals })` | your own `SIGINT` handler that aborts `launch(engine, { signal })` |
| `Host`, `Session`, `CoreFixtures` types | `Context` |

`launch()` from `@e2e-dev/core` is now independent of the test runner. Inside a test, use the [`launch` fixture](https://e2e.com/docs/reference/context#launch) so the runner closes the client and reports its steps. To share recordings between localhost and preview deployments, set [`appIdentity` and `environment`](https://e2e.com/docs/reference/core#appidentity).
