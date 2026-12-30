---
'e2e': patch
---

Fix how a run stops:

- One Ctrl-C under `npm test` or `npx` no longer force-stops the run.
- `afterEach` hooks and the report still run when a package in the config exits on signals.
- Closing the terminal shuts down like Ctrl-C.
- `server()` waits until its process exits, and does not leave it running after a service throws.
