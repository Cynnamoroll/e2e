---
'@e2e-dev/browserstack': patch
---

Add `local` and `localIdentifier` to `browserstack()` to send device traffic through a `BrowserStackLocal` tunnel on the machine that runs the tests.

```ts
browserstack({
  device: 'Google Pixel 9',
  osVersion: '16.0',
  app: 'bs://<app-id>',
  local: true,
  localIdentifier: 'ci-runner-1',
});
```

See [BrowserStack options](https://e2e.com/docs/integrations/browserstack#options).
