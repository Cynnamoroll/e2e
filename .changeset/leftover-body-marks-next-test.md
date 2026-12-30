---
'e2e': patch
---

Fix how tests skip, retry, and time out:

- A test, hook, or teardown that blocks the event loop past its timeout now fails.
- Code that a timed-out test left running no longer changes the next test.
- `test.skip(condition, reason)` does nothing when the condition is falsy, and fails when it is a promise or a function. `test.fixme`, `test.fail`, and `test.slow` do the same.
- A `serial` group keeps earlier results when a retry's `beforeAll` fails, and is not retried when `afterAll` fails too.
- `skip`, `platforms`, and `session` on a `describe` inside a `serial` group fail collection.
