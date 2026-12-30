---
'e2e': minor
'@e2e-dev/core': minor
---

**Breaking:** Redact only whole secret values, as written, JSON-escaped, or URL-encoded.

Redaction no longer matches parts of a value, base64, other letter cases, or HTML escapes, so a secret `customer-83910` no longer hides the word `customer`. A `server()` startup error masks only registered secrets, not every `env` value. Text downloads over 16 MiB are kept as served and labeled `redaction: 'incomplete'`.

#### Migration

List a sensitive `env` value, or a part of a value that your app prints alone, under `secrets`:

```diff
  export default defineConfig({
+   secrets: { dbPassword: process.env.DB_PASSWORD },
    services: { api },
    targets: [{ engine: web({ app: { service: 'api' } }) }],
  });
```

For a provider key that a test loads itself, call `registerProviderKey(name, value)` from `e2e/agent`. See [Redaction](https://e2e.com/docs/reference/security#redaction).
