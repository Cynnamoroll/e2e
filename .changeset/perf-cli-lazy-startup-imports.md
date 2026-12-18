---
'e2e': patch
---

Speed up CLI startup by deferring config loader, telemetry event, signal, step-socket, and subcommand imports until needed.
