---
'e2e': patch
'@e2e-dev/core': patch
---

Fix secrets that could reach reports, terminal output, or model prompts:

- values with a trailing newline or an ANSI escape inside them, and values that span lines
- navigation errors with credentials or a query string in the URL
- test tags and tool descriptions
- text downloads such as `.md`, `.yaml`, and `.log`, or with an uppercase extension
- errors from a standalone `launch()`
