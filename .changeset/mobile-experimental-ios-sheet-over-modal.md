---
'@e2e-dev/mobile-experimental': patch
---

Fix locators on an iOS simulator finding nothing in a sheet of half the height that opens over a full-screen modal screen. The sheet was missing from what the engine read, so `getByText()` and `getByTestId()` inside it failed with `LOCATOR_NOT_FOUND`.
