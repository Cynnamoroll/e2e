---
'@e2e-dev/web': patch
---

Stop a stalled ffmpeg download for video recording after 5 minutes, so a later recording starts a fresh download. A recording still waiting on it fails with `BROWSER_INSTALL_FAILED`.
