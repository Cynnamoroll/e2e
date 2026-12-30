---
'@e2e-dev/mobile': minor
---

**Breaking:** Measure Android coordinates in density-independent pixels (dp) instead of physical pixels, matching iOS points.

This applies to element boxes, `screen.viewport()`, screenshot `clip` rectangles, points, and `unstable_raw`.

#### Migration

Divide hard-coded points and `clip` rectangles by the display density, such as 2.625 on a 420 dpi device. Regenerate Android `toHaveScreenshot` baselines with `e2e run --update-snapshots`, or set `scale: 'device'` to keep the native size. To keep physical pixels:

```diff
- engine: mobile({ platform: 'android', app }),
+ engine: mobile({ platform: 'android', app, coordinates: 'px' }),
```

Android devices on Revyl, and daemons older than agent-device 0.21.47, need `coordinates: 'px'`. See [coordinates](https://e2e.com/docs/reference/mobile#coordinates).
