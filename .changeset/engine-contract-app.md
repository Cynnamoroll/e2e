---
'e2e': minor
---

**Breaking:** Replace the engine contract in `e2e/engine`. This affects only custom engines.

#### Migration

```diff
- export interface KioskEngine extends EngineHandle<{}, 'kiosk'> {}
+ export interface KioskEngine extends Engine<undefined, 'kiosk'> {}
```

The `@e2e-dev/core` changelog for 0.27.0 lists the changes. Port the engine with [Writing an engine](https://e2e.com/docs/writing-an-engine).
