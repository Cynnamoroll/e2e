---
'@e2e-dev/electron': patch
---

Add `electron({ touchscreen: true })` to send taps, long presses, drags, and swipes as touch input.

```ts
targets: [{ name: 'electron', engine: electron({ app: { appPath: '.' }, touchscreen: true }) }],
```

`click()`, `hover()`, and `screen.mouse` stay mouse input. See [touchscreen](https://e2e.com/docs/reference/electron#touchscreen).
