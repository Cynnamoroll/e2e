---
'e2e': patch
---

Speed up test file collection. Test and hook declaration locations now resolve without repeating stack walks and source-map lookups, and every reported location, async or source-mapped, is unchanged.
