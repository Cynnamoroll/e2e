---
'e2e': patch
'@e2e-dev/html-reporter': patch
---

Fix reports that showed the wrong details:

- The markdown summary listed screenshots of other tests in a `serial` group, blamed a member for a sibling's failure, and divided cached tokens by input plus output.
- The reason for a skipped `serial` member named the wrong test.
- `e2e merge-reports` counted setup runs on other shards as retries in CTRF.
