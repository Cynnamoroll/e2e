---
'@e2e-dev/web': minor
---

**Breaking:** Fail `screen.back()`, `screen.forward()`, and the agent's `back` with `ACTION_FAILED` when the tab has no page in that direction. `browser.back()` and `browser.forward()` used to resolve without moving.

#### Migration

Remove the call, or navigate first so there is a page to go to:

```diff
- await browser.goto('/orders');
- await browser.forward();
+ await screen.navigate('/orders');
```

See [reload, back, forward](https://e2e.com/docs/reference/web#reload-back-forward).
