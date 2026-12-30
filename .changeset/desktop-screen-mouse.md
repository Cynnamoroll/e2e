---
'@e2e-dev/desktop': patch
---

Add `screen.mouse` with `move`, `down`, and `up`, for drags that pause before the release. It needs `desktop({ physicalInput: true })`.

```ts
await screen.mouse.move(120, 300);
await screen.mouse.down();
await screen.mouse.move(240, 300);
await expect(screen.getByTestId('preview')).toHaveText('50%');
await screen.mouse.up();
```

See [screen.mouse](https://e2e.com/docs/reference/desktop#screen-mouse).
