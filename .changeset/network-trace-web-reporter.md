---
'@e2e-dev/web': patch
'@e2e-dev/html-reporter': patch
---

Add network requests to web traces, and a Network tab to the HTML report.

A kept trace lists each request with its status and timing, and the redacted body of a 4xx or 5xx response. See [Debugging](https://e2e.com/docs/debugging).
