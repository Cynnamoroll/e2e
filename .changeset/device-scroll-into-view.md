---
'@e2e-dev/mobile': patch
---

Add `locator.scrollIntoView()` on devices. It drags an element that is cut off by its list toward the middle.

```ts
await screen.getByTestId('row').scrollIntoView();
```

See [Scrolling](https://e2e.com/docs/reference/mobile#scrolling).
