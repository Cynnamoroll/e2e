---
'e2e': patch
'@e2e-dev/core': patch
---

Add more detail to failure messages:

- `LOCATOR_NOT_FOUND` lists up to three similar accessible names, and names the locator's options, such as `level` and `exact`.
- An action that times out says why the element was not ready.
- A failed `screen.navigate()` ends with the browser's reason, such as `net::ERR_ABORTED`.
- `AggregateError` shows each error it holds, and a thrown object shows its content instead of `[object Object]`.
- Reports name the line of the failing call instead of the `test()` line for assertions that time out.
- `expect` prints `undefined`, `-0`, `NaN`, `Map`, and `Set` values as they are.
