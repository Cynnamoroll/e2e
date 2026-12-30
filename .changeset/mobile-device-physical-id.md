---
'@e2e-dev/mobile': patch
---

Allow a physical device in `mobile({ device })` and `e2e run --device`, by iOS UDID or Android `adb` serial.

```ts
mobile({ platform: 'ios', device: '00008030-001A2B3C0E12802E', app: { bundleId: 'com.example.app' } });
```

See the [mobile reference](https://e2e.com/docs/reference/mobile).
