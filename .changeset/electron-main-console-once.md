---
'@e2e-dev/electron': patch
---

Fix `app.logs` recording a main-process `console.trace()`, `console.assert()`, `console.count()`, `console.group()`, `console.timeEnd()`, or `console.table()` call twice. Each call now adds one entry at its documented level, as a window's call does, so `console.trace()` no longer adds an `error` entry and `console.table()` logs its data, not the printed table.
