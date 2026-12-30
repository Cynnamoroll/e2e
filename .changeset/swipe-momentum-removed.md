---
'e2e': minor
'@e2e-dev/core': minor
'@e2e-dev/web': minor
'@e2e-dev/electron': minor
'@e2e-dev/mobile': minor
'@e2e-dev/desktop': minor
---

**Breaking:** Replace `momentum` with `distance` and `duration` on `swipe()` and `scrollUntilVisible()`.

`distance` is the fraction of the container to scroll, up to `1`. `screen.swipe()` and `screen.scrollUntilVisible()` now scroll the container under the center of the screen, and `scrollUntilVisible()` scrolls the element it finds into view.

#### Migration

```diff
- await screen.swipe({ direction: 'down', momentum: 'fast' });
+ await screen.swipe({ direction: 'down', distance: 1 });
- await screen.scrollUntilVisible(row, { momentum: 'none' });
+ await screen.scrollUntilVisible(row, { distance: 0.5 });
```

On the web, `'fast'` scrolled 1.5 viewports, so swipe twice to go further than one container. On a device, lower `duration` when you want a fling. See [screen.swipe](https://e2e.com/docs/reference/screen#screen-swipe).
