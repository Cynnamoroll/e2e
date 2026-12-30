---
'@e2e-dev/core': minor
---

**Breaking:** Replace the engine contract in `@e2e-dev/core/engine` and `e2e/engine`. This affects only custom engines, and there is no compatibility layer.

#### Migration

Port the engine with [Writing an engine](https://e2e.com/docs/writing-an-engine) and the [engine reference](https://e2e.com/docs/reference/engine). The main changes:

- **Lifecycle**: `provision()` reserves devices or downloads, `start()` runs once per runtime, and `runtime.launch()` opens each isolated context. They replace `init`, `prepare`, `startAttempt`, `settleAttempt`, `endAttempt`, and `finish`. Close handles and runtimes with `dispose()`.
- **App**: the factory validates its own `app`. Implement `appIdentity()`, set `baseUrl` on the handle, and handle `openApp` and `closeApp`. `platform` is required.
- **Fixtures**: return members from the handle's `extend()` hook and describe them with `ContextBase` and `EngineExtensionOf`. They appear on `context`, `app`, and `screen`.
- **Tabs and windows**: declare `screens: { list, focus, close, open? }` and read `call.screenId`.
- **Types**: `EngineHandle` is gone. Use `Engine`, which `defineEngine()` returns unchanged.
- **Data**: screenshots, videos, downloads, and storage are `Blob`s. Core reads screenshot size from the PNG, so drop `width`, `height`, and `maskedRegionCount`.
- **Actions**: `SwipeAction` takes `distance` and `durationMs`. Mouse clicks from `click()` carry `pointer: 'mouse'`. `WebResponse` requires `ok` and `statusText`.
- **Removed**: the out-of-process protocol (`connectEngine`, `serveEngine`, transports), `readPngSize`, `readStyle`, `expressionSelectors`, `ENGINE_ERROR_CODES`, `KEY_MODIFIERS`, and the `ProviderRecording*` types, which `@e2e-dev/web` and `@e2e-dev/mobile` now export.
- **New**: `logs` and `errors` for `app.logs` and `app.errors`, `CallBudget`, `OperationQueue`, `validateOverrides()`, `redactions()`, `SemanticNode.childrenOutOfView`, and a `labels` option on `resolveExpression`.

An engine can report an app it cannot reach with the `APP_UNREACHABLE` error code, and core adds the hint about starting it.

```diff
- import { defineEngine, type EngineHandle } from 'e2e/engine';
- export interface KioskEngine extends EngineHandle<{}, 'kiosk'> {}
+ import { defineEngine, type Engine } from 'e2e/engine';
+ export interface KioskEngine extends Engine<undefined, 'kiosk'> {}
```
