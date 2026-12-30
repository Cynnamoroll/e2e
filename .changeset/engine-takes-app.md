---
'e2e': minor
'@e2e-dev/core': minor
---

**Breaking:** Move the app under test from the target into the engine call, and start it with a `server()` service instead of `app.command`.

#### Migration

```diff
- import { defineConfig } from 'e2e';
+ import { defineConfig, server } from 'e2e';
  import { web } from '@e2e-dev/web';

+ const app = server({
+   executable: 'pnpm',
+   args: ({ port }) => ['dev', '--port', String(port)],
+   autoStart: false,
+ });
+
  export default defineConfig({
+   services: { app },
    targets: [{
      name: 'web',
-     engine: web(),
-     app: {
-       url: 'http://127.0.0.1:0',
-       command: { executable: 'pnpm', args: ['dev', '--port', '{port}'] },
-       identity: 'shop',
-     },
+     engine: web({ app: { service: 'app' } }),
+     appIdentity: 'shop',
    }],
  });
```

- An app that is already running needs only `web({ app: { url } })`. Mobile, desktop, and Electron targets move `bundleId`, `appPath`, and `launchArguments` the same way.
- `app.identity` and `app.environment` become `appIdentity` and `environment` on the target. `environment` now always defaults to `'test'`. It used to be `'production'` for a deployed URL, so set it if you relied on that.
- `server()` waits until the server answers, picks a free port per run unless you set `port`, and is shared by every target that uses it. `autoStart: false` starts it only for targets that need it, as `command` did.
- Every target needs an `engine`, and the target's `platform` key is gone. `e2e init --engine none` is gone too. To test only an API, use a [small `defineEngine()` target](https://e2e.com/docs/api-testing#without-a-browser).
- In `e2e mcp`, pass the app to `open_session` in the engine options: `{ engine: { package: '@e2e-dev/web', options: { app: { url } } } }`.

See [The app under test](https://e2e.com/docs/reference/config#the-app-under-test) and [`server()`](https://e2e.com/docs/reference/config#server).
