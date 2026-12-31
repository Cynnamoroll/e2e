# @e2e-dev/mobile-experimental

An experimental mobile engine for [`e2e`](https://www.npmjs.com/package/e2e).
It drives iOS simulators, iPhones and iPads, Android emulators, and Android
phones through a Rust driver loaded into the test process, with no daemon.

It has the same API as [`@e2e-dev/mobile`](https://www.npmjs.com/package/@e2e-dev/mobile),
so a test written against `screen`, `expect`, `app`, `agent`, and `context`
runs on either one.

> [!WARNING]
> **This package is experimental.** Its API and behavior can change in any
> release, including a patch. Use `@e2e-dev/mobile` for production suites, and
> pin this package to an exact version.

## Set up

```bash
npm install --save-dev --save-exact e2e @e2e-dev/mobile-experimental
```

npm installs the native driver for your machine with it. There are builds for
macOS (arm64 and x64), Linux x64 with glibc 2.28 or later, and Windows x64. No
Rust toolchain is needed.

If you build from a checkout, rebuild the native driver after switching
revisions. The JavaScript package loads a local build before the installed driver.

- **iOS** needs a Mac with Xcode, and a simulator runtime or a paired iPhone
  or iPad.
- **Android** needs the Android SDK, on any of the three systems, and a device
  on Android 9 (API 28) or later. [apksim](#android-apps-without-an-emulator-apksim)
  needs the Android CLI instead.

Pick the engine in the config:

```ts title="e2e.config.ts"
import type { E2EConfig } from 'e2e';
import { mobile } from '@e2e-dev/mobile-experimental';

export default {
  targets: [
    { name: 'iphone', engine: mobile({ platform: 'ios', app: { bundleId: 'com.apple.Preferences' } }) },
    { name: 'pixel', engine: mobile({ platform: 'android', app: { bundleId: 'com.android.settings' } }) },
  ],
} satisfies E2EConfig;
```

`npx e2e doctor` checks the setup before a run.

### iPhones and iPads

A physical iPhone or iPad runs signed code only, so the engine signs its runner
with your Apple Development certificate. There is nothing to add to
`e2e.config.ts`: the engine finds the team in your keychain. If you have
certificates of several teams, it takes the one whose provisioning profile fits
the phone best, and otherwise the one with the newest certificate.

Without a certificate, sign in under Accounts in Xcode's settings and create one
under Manage Certificates.

These environment variables override what the engine finds. Simulators ignore
them.

| Variable | What it does |
| --- | --- |
| `E2E_IOS_TEAM_ID` | The team that signs: 10 capital letters and digits, under Membership details at developer.apple.com/account |
| `E2E_IOS_BUNDLE_PREFIX` | Start of the runner's bundle ids. Default: `dev.e2e.` and the team id in lowercase |
| `E2E_IOS_ALLOW_PROVISIONING_UPDATES` | `1` or `true` lets Xcode register the phone and create provisioning profiles in the team's account. Off by default |

A recording of a physical device is made from screenshots, so it has fewer
frames a second than a simulator's: about 7 on an iPhone 16.

The taps of `doubleTap()` and `tap({ count })` land about 120 ms apart on a
physical iPhone or iPad, measured on iOS 27. Where XCTest cannot send
them as one event, each tap is an event of its own, and they land about 260 ms
apart: too slow for a double tap recognizer that waits 200 ms for the second
tap, as the one of react-native-gesture-handler does by default. A count fails
before the first tap when 260 ms a tap does not fit in the call's timeout, and
says how long it can take: raise `timeout` for it.

### iOS locators

The tabs at the top of an iPad are `tab`s in locators, as the ones at the bottom
of an iPhone are. UIKit gives them no test id, so find them by name:
`screen.getByRole('tab', 'Library')`.

A SwiftUI `Menu` is a `button` in locators. Tapping a menu in a `List` presses
its trigger inside the row.

A text that its app marks as a link is a `link`, such as a React Native `Text`
with `accessibilityRole="link"`.

A button that iOS also marks as a heading is a `button`, such as the header of
a SwiftUI `DisclosureGroup`.

`toBeEditable()` reads from UIKit whether a native field takes text. A text
field is editable unless it is disabled, and a text view that cannot be edited
is read-only. A field of a web view has no read-only state, and neither has a
text view whose app sets its accessibility traits itself.

While a popover is open, such as the calendar of a compact date picker, locators
also find what it leaves in view of the screen behind it. Those nodes take no
tap until the popover closes.

A read takes longer while a popover is open, because the screen is read twice:
once for the popover and once for what is behind it. With the calendar of a
compact date picker open (about 210 nodes), a read took 67 ms on a simulator
(iOS 26.2) and 224 ms on an iPhone 16 (iOS 27.3). The same calendar shown
inline, read once, took 48 ms and 131 ms. A modal screen costs a simulator one
small request more: a read took 13 ms with a full screen modal open (11 nodes)
and 22 ms on the screen behind it (47 nodes). These are medians of 15 to 21
reads on an M4 Pro Mac that was busy with other runs, at a load average of 13
to 24.

### Typing on a simulator during a run

A session disconnects the simulator's hardware keyboard. To type in that
simulator yourself afterwards, turn on I/O > Keyboard > Connect Hardware
Keyboard in the Simulator menu.

iOS 26 and earlier ignore Shift without that keyboard. A fill needs Shift for
capitals, for symbols such as `@`, and to replace what a field holds. The engine
attaches the keyboard for such a fill, so the software keyboard leaves and comes
back, which takes about a second. If the app moves the focus meanwhile, the fill
fails and types nothing.

### Settings a session leaves on a simulator

A session turns on two accessibility settings, `ApplicationAccessibilityEnabled`
and `AutomationEnabled` in `com.apple.Accessibility`, and leaves them on. Xcode's
own UI tests set the second one too. Without it, the switches in Apple's Settings
have no name and no state. An app that was open before picks it up when it starts
again.

### Keyboards on a simulator

Text is typed with the keys of a US keyboard. During a session, each keyboard
under Settings > General > Keyboard gets the US hardware layout, also after
`setLocale`. The keyboard on the screen stays the one of the language. Japanese,
Chinese, Korean, Vietnamese, and Thai keyboards change what is typed whatever
the layout, so a session shows the English one instead.

Closing the session puts the keyboards back. A run that was killed leaves the US
layout on.

On iOS, a coordinate tap, double tap, or long press is refused if the software
keyboard or its dock covers the point, or if the engine cannot place the
keyboard. Call `screen.keyboard.dismiss()`, then read the screen again before
tapping the underlying control.

### Names of Android controls

A button, tab, checkbox, or another control with no label of its own is named
by the text and descriptions inside it, joined with `, ` as on iOS. Controls and
fields nested in it are left out. So `getByRole('button', 'Save')` finds a
Jetpack Compose `Button` that holds `Text("Save")`.

A text field with no description of its own is named by its hint, also once it
holds text: `getByLabel('Email')` finds a field whose hint is `Email` before and
after a fill.

Android describes a Compose tab or switch, and some React Native roles, in the
language of the device. The engine knows the English descriptions only. In
another language a Compose tab or switch is a `group` that takes no name from
its content, so find it by test ID or text there.

### Values of Android sliders

A `SeekBar`, a Compose `Slider`, or a progress bar whose app wrote no state has
its position as its value: `30`, where Android says `30%`, `30.0`, or
`30 percent.`. A state the app wrote stays the value as written: `4 of 5`,
`0 seconds`, `30 dB`, `$120`.

The engine tells the two apart by the form of the text, so two cases read
wrong. A state of the app that ends in a full stop and holds the same number as
the percentage reads as the position: `30 dB.` on a range of 0 to 100 reads
`30`. And Compose writes its percentage in the language of the device: in
Finnish, Japanese, Russian, and others where it does not end in a full stop or
holds another sign, it stays the value as written (`30 prosenttia`).

### Android app launch

Before it opens an app or deep link on Android, the engine turns on a display
that is off and leaves a lock screen that takes only a swipe. It never enters a
PIN, pattern, or password: unlock that device first. The engine reports its
locked screen before launching or restarting the app.

An emulator that the engine boots leaves its lock screen by itself, unless the
lock has a PIN, pattern, or password.

A session that opens while Android is still starting, as after the device or
its system restarted, waits for it for up to 30 seconds.

### Swipes on a simulator and on Android

A swipe of 800 ms, the default for scrolling, takes 400 ms there. It ends just
as slowly, so the content stops where it would have. This is timing only and
changes no setting.

On a physical iPhone or iPad a swipe of 800 ms or longer takes its full time
and slows to a stop the same way, so a list rests where it was dragged.

### Android apps without an emulator (apksim)

`apksim`, part of Google's [Android CLI](https://developer.android.com/tools/agents/android-cli),
runs an APK as a process on macOS or Linux. Name an instance to use it:

```ts
mobile({
  platform: 'android',
  device: 'apksim:demo',
  app: { bundleId: 'com.example.app', appPath: './app-debug.apk' },
});
```

Download it once with `ANDROID_CLI_APKSIM=1 android apksim -- instances`. The
first install creates the instance, and each instance has its own apps and runs
one at a time.

> [!WARNING]
> The app runs as you, with no sandbox: it can read and write your files. Run
> only APKs you trust. The engine never picks an instance by itself, so set
> `device`, `E2E_DEVICE`, or `--device`.

The app does not inherit the runner's environment, so API keys and CI tokens
there are not passed to it. It gets `HOME`, `PATH`, the user, temp, and locale
variables, `JAVA_HOME`, the Android SDK paths, and names that start with `XDG_`
or `DROIDSIM_`.

What to expect:

- The first `open` of an app installs a helper, `dev.e2e.android`, into the
  instance and starts the app with it. The engine reads the screen through the
  helper, as on a device: React Native `testID`s, Compose test tags, resource
  ids, roles, headings, hints, and what is checked or selected.
- A screen with a WebView crashes the app. apksim has no WebView for an app
  that starts with a helper.
- An activity that extends `AppCompatActivity`, as a React Native one does,
  crashes as it starts now and then. That is rare on a quiet machine. With
  three instances running at once, up to one start in five crashed. The error
  names the signal and the crash report. Open the app again, or use an Android
  emulator. An activity that extends `ComponentActivity` starts every time.
- `fill()` sets the text inside the app, where apksim logs nothing. It takes
  `sensitive` text and fills password fields. A field that refuses text set
  that way gets it typed through apksim instead. `sensitive` text and password
  fields never go that way, nor does a field that gives its keyboard no input
  type: the helper types into those.
- Typed text (`type()`, `pressSequentially()`, and a fill the field refused to
  take directly) goes through apksim, which writes it to
  `~/.apksim/run/<instance>/last_crash.txt` if the app crashes. Text typed into
  a password field goes through the helper instead and is not written. A
  character there that no key types fails with `INVALID_ARGUMENT`: fill the
  field instead. `sensitive` text is never typed: fill the field with it.
- The app's clock is in UTC, whatever the time zone of your machine.
- An app that something else started in the instance has no helper. apksim then
  says less of its screen: no React Native `testID`, headings, hints, or slider
  values, and for classic views no `tab` role and nothing about what is checked
  or selected, so `toBeChecked({ checked: false })` passes there even when the
  box is checked. `fill()` types its text through apksim there, and `sensitive`
  input and password fields are refused with `UNSUPPORTED_CAPABILITY`.
  `app.open({ restart: true })` starts it with the helper.
- An instance directory that other users can write in is refused. Run
  `chmod go-w` on it.
- The session ends the app it started when it closes.
- There is no home screen, lock, biometrics, clipboard, Wi-Fi or airplane mode,
  locale, video, or saved app state, and no other app: a link that leaves the
  app opens nothing. Every permission is granted, and none can be denied.

## Move from `@e2e-dev/mobile`

Change every import, including `@e2e-dev/mobile/tools`: device tools take only
engines from their own package. `mobile()` takes the same options for local
devices, and the [mobile reference](https://e2e.com/docs/reference/mobile)
covers them. These parts differ:

- **Hosted devices:** `device` names local devices only. Device providers and
  the `/lease` entry stay in `@e2e-dev/mobile`.
- **Open sessions:** a run always opens a session of its own.
  `AGENT_DEVICE_SESSION`, a `session` that names an open one, and the other
  `AGENT_DEVICE_*` variables do nothing. For a physical iPhone, use the
  [`E2E_IOS_*` variables](#iphones-and-ipads).
- **Devices of a run:** a run holds its devices until it ends, also between
  tests. A second run by the same user takes other devices, or fails when none is
  free. Runs of `@e2e-dev/mobile` do not see this, so give the two engines
  different devices.
- **Raw driver:** `context.unstable_raw` and `unstable_deviceSession()` hold a
  `driver` in place of `client`. Its operations answer `{ ok: true, value }` or
  `{ ok: false, error }`. There is no `selection`, and the driver has no command
  for the system text size or animations.
- **Links into a closed app:** `screen.navigate()` starts the app with the link
  itself, so the app builds the screens behind the linked one. An iOS simulator
  does this for a custom scheme the app declares, when the target has no launch
  arguments. A physical iPhone does it for every link, with or without launch
  arguments: a web link goes to the app too, and not to the browser. Otherwise
  the app starts first and then gets the link.
- **Crashed apps on Android:** `app.open()` and `screen.navigate()` restart an app
  that shows its crash dialog, with the target's launch arguments and
  permissions.
- **Keyboard on Android:** the device's own keyboard stays in use and covers the
  lower part of the screen after a fill. `@e2e-dev/mobile` types with one that
  shows nothing. Call `screen.keyboard.dismiss()` before you tap something under
  the keyboard.
- **Names on Android:** a control with no label [takes its name from its
  content](#names-of-android-controls), and the tabs and switches of Jetpack
  Compose have the `tab` and `switch` roles on a device set to English.
- **Values, images, and toasts on Android:** a `SeekBar` or a Compose `Slider`
  has [its position as its value](#values-of-android-sliders) (`30`), an image
  that takes taps has the role `button`, and the message of a toast is on the
  screen for as long as it shows. A toast takes no touches, so a tap on its
  message is refused as covered.
- **Covered controls on Android:** a tap on a control that lies wholly under a
  view that takes touches is refused as covered. A native view that can take
  focus counts as one, also when it would let the touch through.
- **Nodes outside their view on iOS:** iOS does not say whether a view cuts off
  what lies outside it. A node that lies wholly outside a view it is in reads as
  hidden when accessibility finds another element where it lies, and as visible
  when it finds the node there, as for a menu that hangs below its parent. One
  that is drawn there under something else reads as hidden too, not as covered.
  What is in a hidden node is hidden with it, except a node that is found where
  it lies itself: a row of a menu shows also when a badge lies over the middle
  of the menu. Up to 16 such nodes are asked about in one read.
- **Landscape and the home screen on iOS:** the engine asks accessibility what
  lies at a point only in an app in portrait. In landscape and on the home
  screen, a tap on a node that lies under another view can press that view, and
  a node that a view cuts off whole reads as visible.
- **Replay cache:** recordings carry over. Re-record an Android step that taps
  something the keyboard now covers.
- **Touches at a point:** `screen.swipe({ from, to })` waits for the screen to
  stop moving, for up to `transition`, also when a step read the screen since the
  last action. When a step read a sheet that just came in on an iOS simulator, it
  and `screen.tapAt()` wait until 650 ms after that read, because iOS drops
  touches on a sheet that is moving in. Without such a read they wait only for
  `transition`.
- **Screens that never stop moving:** something that moves in a loop, such as a
  marquee or a pulsing row, doesn't hold up an action on a control that stays in
  place. The first action after the loop starts waits out `transition` once, and
  the next ones go out right away. When a test leaves the device alone for more
  than a second on Android, or three on an iOS simulator, the next action waits
  again, for up to a second. So does an action on Android in the two and a half
  seconds after a swipe or a drag, while a list may still be coasting, and the
  first one after the app shows other views, such as a list in place of a
  spinner. On an iOS
  simulator, a change of screen that an app animates for longer than a second
  reads as an animation that repeats, so a touch can go out before it ends, and
  the app drops it. A control that itself keeps moving, such as a
  button that glides back and forth, is pressed where it is heading once it has
  moved for a second. One that moves too fast for its size, so that the press
  could land beside it, still fails with `the element never stopped moving`. So
  do `doubleTap()` and `tap({ count })` with more than one tap, which all go to
  one point: they wait for the control to hold still. An
  action on an element found by its test ID goes out
  even when the element's own text keeps changing, such as a row with a
  counter. `scrollTo()` reaches the edge of a list whose rows change by
  themselves, such as rows with a timer or a pulsing dot. In `@e2e-dev/mobile`
  those changes read as movement and it drags until the timeout.
- **`context.foregroundApp()` on iOS** reads the device, so after
  `context.home()` it fails with `APP_NOT_OPEN` instead of naming the app the
  test opened.
- **Another app in front on iOS:** the screen is the app in front. The app the
  test opened stays listed after it as hidden elements, so a test can still
  read what it showed: on a simulator as it was when iOS stopped it a moment
  after it left, on a physical iPhone as it was at the first read after it
  left. An app that answered no read after it left is not listed. A locator
  matches those elements only where the app in front has no match of its own,
  and they count as outside the viewport. `getByRole` matches no hidden
  element, so it finds none of them: use `getByTestId`, `getByText`, or
  `getByLabel`. A tap, a swipe, or a scroll on one waits for the app to be in
  front again, and fails with `ACTION_FAILED` and a message that names the app
  and says to bring it back with `context.app.open()`. A browser the app opens
  inside itself, such as a sign in session, is part of the app's own screen
  and is listed with it.
  `@e2e-dev/mobile` lists only the app the test opened.
- **Notification banners:** on iOS the banner of a notification is listed over
  the app in front, so a locator finds it and a tap on it opens the
  notification. `@e2e-dev/mobile` does not list it. On Android a tap on a
  notification waits until 700 ms after the engine first read it, because
  Android drops touches on a notification that just came in.
- **System alerts on iOS:** while a system alert such as a permission prompt
  covers the app, the screen lists the app with the alert over it. A tap, a
  swipe, or a scroll on an element of the app, or a swipe on the screen, fails
  with a message that has the alert's title and says how to answer it:
  `context.alert('dismiss')` or `context.alert('accept')`. The engine answers
  no alert on its own.
- **Biometrics:** `context.setBiometrics()` and `context.enrollBiometrics()`
  fail with `UNSUPPORTED_CAPABILITY` for a sensor the simulator doesn't have,
  such as `touchid` on a Face ID iPhone. `fingerprint` works on an Android
  emulator only, because Android 14 and later have no
  `cmd fingerprint touch` for a phone.
- **Error codes:** some failures that were `ENGINE_FAILURE` have a code of
  their own. `context.alert()` with no alert and a link no app opens are
  `ACTION_FAILED`, opening an app that isn't installed is `TEST_SETUP_FAILED`,
  and a `device` that doesn't exist is `INVALID_CONFIG`.

## Entry points

| Import | What it has |
| --- | --- |
| `@e2e-dev/mobile-experimental` | `mobile()`, its types, and `test` with typed device methods on `context` |
| `@e2e-dev/mobile-experimental/engine` | `mobile()` and its types without the test runner, for `@e2e-dev/core` programs |
| `@e2e-dev/mobile-experimental/tools` | `mobileTools()`, `tvTools()`, `foldTools()`, and `unstable_deviceSession()` for agents |

## Building the driver

In a checkout of this repository, `cargo` builds the driver
(`crates/e2e-mobile-napi`) for your machine into this package's directory, and
the engine loads it from there. It needs [rustup](https://rustup.rs), and on
Windows the MSVC build tools:

```bash
pnpm install
pnpm build
pnpm --filter @e2e-dev/mobile-experimental run build:native
```

## License

Apache-2.0

The driver has code of others, whose licenses are in the platform packages'
`THIRD_PARTY_LICENSES.md`.
