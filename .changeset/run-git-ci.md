---
'e2e': minor
---

**Breaking:** Rename the git, CI, and project fields in `report.json`.

#### Migration

```diff
- report.run.vcs?.branch
+ report.run.git?.branch
- report.run.environment.ci
+ Boolean(report.run.ci)
- report.run.project.configDigest
+ report.run.project.digest
```

`run.ci` holds the provider, run ID, job, URL, and pull request on GitHub Actions, GitLab CI, CircleCI, and Buildkite, and is `{}` on another CI. Target records carry `appIdentity` instead of `baseOrigin`. In `ctrf.json`, `configDigest` is now `projectDigest`. `e2e merge-reports` rejects reports from older versions.
