---
'e2e': patch
---

Fix `e2e init` writing the wrong URL for a Next.js app whose `dev` script starts it next to another server, such as `concurrently "next dev" "json-server --port 3001"`. The web target now uses the port of the `next` command.
