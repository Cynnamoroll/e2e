---
'@e2e-dev/mobile-experimental': patch
---

Fix `tap({ position })` and `boundingBox()` on iOS for the dimmed area around a sheet, `getByTestId('PopoverDismissRegion')`. Its box was three screens wide and tall, so a tap at an offset from its corner failed as outside the screen.
