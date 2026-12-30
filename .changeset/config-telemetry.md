---
'e2e': patch
---

Add `telemetry: false` in `e2e.config.ts` to turn off anonymous usage telemetry for a whole project.

Telemetry is now sent by a background process, so commands exit without waiting for it. It also counts results per browser and more kinds of errors. See [Telemetry](https://e2e.com/docs/telemetry).
