---
'e2e': patch
---

Fix `e2e mcp` writing no test line, or one by role alone, for an action on a desktop table, list, or group that has a test id. The line now uses the test id or the position as before.
