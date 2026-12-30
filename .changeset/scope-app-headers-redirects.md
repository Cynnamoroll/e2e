---
'@e2e-dev/web': minor
---

**Breaking:** Send `app.headers` only to the app's origin and to `app.credentialOrigins`, also after a redirect.

They are no longer forwarded to an identity provider, or when `app.url` redirects from `http:` to `https:` or to `www`.

#### Migration

Use the final URL as `app.url`, or list each redirect target that needs the headers:

```diff
  web({
    app: {
      url: 'https://preview.example.com',
      headers: { 'x-preview-token': process.env.PREVIEW_TOKEN ?? '' },
+     credentialOrigins: ['https://login.preview.example.com'],
    },
  });
```

A header the browser sets itself, such as `Cookie` or `Referer`, now fails with `INVALID_CONFIG`. Use `context.setCookies()` for cookies. See [`credentialOrigins`](https://e2e.com/docs/reference/web#credentialorigins).
