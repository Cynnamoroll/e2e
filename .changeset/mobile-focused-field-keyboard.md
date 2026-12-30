---
'@e2e-dev/mobile': patch
---

Add `screen.keyboard.type()` and `screen.keyboard.press()` to type into the focused field, with `Backspace` on iOS and Android.

```ts
await screen.keyboard.type('hello');
await screen.keyboard.press('Backspace');
```

See the [mobile reference](https://e2e.com/docs/reference/mobile).
