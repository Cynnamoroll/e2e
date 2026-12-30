---
'@e2e-dev/html-reporter': patch
---

Add `htmlReport()` to render the report in memory, and `media: 'screenshots'` for a smaller file.

```ts
import { htmlReporter } from '@e2e-dev/html-reporter';

export default {
  reporters: ['list', htmlReporter({ media: 'screenshots' })],
};
```

See [HTML report](https://e2e.com/docs/html-report#share-it-from-ci).
