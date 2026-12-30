---
'@e2e-dev/mobile': minor
---

**Breaking:** Upgrade `agent-device` to 0.22.21, which no longer accepts plain `http://` daemons on another host.

#### Migration

Use `https://`, a loopback address, an SSH tunnel, or Tailscale Serve for a remote `daemon.baseUrl`:

```diff
- return { id, daemon: { baseUrl: 'http://mac-mini.local:4310' } };
+ return { id, daemon: { baseUrl: 'https://mac-mini.example.com' } };
```

- A custom `DeviceProvider` whose lease has no `daemon` must start the local daemon before `acquire` returns. `agentDeviceLeases()` does this for you.
- iOS simulators now get native touch events. Taps fail with `UNSUPPORTED_CAPABILITY` when the simulator's touchscreen service is down.
- `context.alert()` finds iOS buttons by their English label.

See [Hosted devices](https://e2e.com/docs/mobile#hosted-devices).
