---
'@e2e-dev/desktop': patch
'@e2e-dev/desktop-win32-x64': patch
---

Add experimental Windows x64 support to `@e2e-dev/desktop`.

```ts
targets: [{ name: 'win', engine: desktop({ app: { appPath: 'build/App.exe' } }) }],
```

`context.platform` is `macos` or `windows`. See [Desktop](https://e2e.com/docs/desktop).
