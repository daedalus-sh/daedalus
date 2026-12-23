# Daedalus for iPhone and iPad

The server in your pocket. The app is the same interface a browser shows (`ui/`), carried as files of the
app and drawn in one web view, whole screen. It opens at once with or without a network, and says itself
what is wrong when the server cannot be reached.

## How it reaches the box

The app is a **light node** of the box. Pairing (a QR code from Daedalus, six digits to compare, the owner's approval) gives it:

- a WireGuard client of the box, confined to two ports, that the app runs **inside itself**. No VPN
  profile and no Network Extension: nothing else on the device uses the tunnel, and the app works
  whether or not the device is on a VPN;
- a node key, with which it links to the controller like every machine and reports itself (battery, OS
  version, model, storage, app version): every minute while it is open, and closed, when iOS grants a
  background refresh (a few times a day, never after the app is swiped away) or its watch hands it a
  fresh reading;
- an access token for the server's pages, which the page itself never sees.

```
the page ── URLSession ── loopback CONNECT proxy ─┐
                                                 ├─ smoltcp TCP ─ WireGuard ─ UDP ─▶ the box
node link (the agent's protocol, pinned TLS) ────┘        <LAN address>:443 and the controller's port
```

The page has no network of its own. It asks the app for an action by name, and the app checks the name, adds
this device's token and sends it (`PageShell`, `PageDoor`). A device that joined before an owner's approval was
asked for (2026-12-22) has a token for `/api/v1` alone: the app asks to pair it again.

## Without a connection

- **What is wrong** is found by the app and told to the page as one of four words (`Trouble`): no network, a
  network from which the tunnel does not reach home, a server that does not answer, a device the server
  removed. The page has the sentences. The app tells it to look again when the network changes or the app
  comes back.
- **What is kept.** An action says at its declaration in Rust whether an app may keep its last answer
  (`.keep()`, off by default; `PageAction.kept` here). `Keeper` keeps those: one file each, closed while the
  device is locked, never in a backup, 24 MB in all. Everything goes when the device is unpaired, when the
  server removes it, and when the server answers for another person or another level.
- Nothing is queued. A change waits, disabled, until the server answers.

Everything below the Swift line is Rust: `core/` is a small library over `agent/core`, the crate the
agent itself is built from. The contract with the box is [`docs/api.md`](docs/api.md).

## Layout

| Path | What |
|---|---|
| `Daedalus/`, `Daedalus.xcodeproj`, `Config/` | The thin app target: `@main`, assets, identity (`App.xcconfig`) |
| `Packages/DaedalusKit/Sources/DaedalusFeature/Core/` | Pure logic, Foundation only: what the page may ask, what is kept, what is wrong, the pair link, a join's requests |
| `Packages/DaedalusKit/Sources/DaedalusFeature/` | `Box` (pairing, transport, calls), `NodeCore` (the Rust library), `PageShell` (the web view and what its page may do), `PairView` |
| `Packages/DaedalusKit/Sources/DaedalusFeature/Screens/` | The interface (`ui/`), built by `scripts/build-screens.sh` or by CI. Not in git |
| `DaedalusWatch/`, `Sources/WatchFeature/` | The watch app: it reads the watch (battery, watchOS, model) and hands that to the iPhone app, which reports it to the box as an accessory of its own node. It also shows the box as the iPhone last saw it |
| `Sources/DaedalusShared/` | What the two apps say to each other (WatchConnectivity's application context) |
| `core/` | The Rust library and its C header (`include/daedalus_ios.h`) |
| `scripts/build-core.sh` | Builds `core/` into `Packages/DaedalusKit/Frameworks/DaedalusCoreFFI.xcframework` |

## Building

iOS 27, Xcode 27, Swift 6. On a Mac with rustup:

```sh
ios/scripts/build-core.sh          # once, and after any change under ios/core or agent/core
ios/scripts/build-screens.sh       # once, and after any change under ui; needs Node and pnpm
open ios/Daedalus.xcodeproj
```

Checks that run without a Mac:

```sh
ios/core/gate.sh                   # the Rust library: fmt, clippy (Linux and both iOS targets), tests
```

The Swift under `Core/` is Foundation-only so it can also be compiled and tested on Linux with a
Swift toolchain. Everything else is compiled by CI's Mac alone.

## Releasing

`.github/workflows/ios.yml` builds and tests every push that touches `ios/`, `agent/core/` or the pages (`ui/`,
`controller-web/`, a module's `page/`): the pages are the app. A push whose last commit says
`[skip testflight]` is tested and not shipped.
Its `testflight` job ships a green `main` to TestFlight once the repository variable
`IOS_DEPLOY_ENABLED` is `true` and the `testflight` environment holds:

| Secret | What |
|---|---|
| `ASC_KEY_ID`, `ASC_ISSUER_ID` | An App Store Connect API key (Admin role) |
| `ASC_KEY_P8_BASE64` | That key's `.p8`, base64 |

Signing is cloud-managed with that key. By hand, once:

1. Register the bundle id `com.santiagotoscanini.daedalus` (App IDs, explicit) at
   <https://developer.apple.com/account/resources/identifiers/add/bundleId>.
2. Create the app with it at <https://appstoreconnect.apple.com/apps> (the **+** beside "Apps", New App,
   platform iOS).
3. On a Mac with the key's `.p8` in `~/Downloads`: `ios/scripts/setup-ci.sh` (it sets the three secrets
   and the variable). The key itself is made at <https://appstoreconnect.apple.com/access/integrations/api>.
The version is `MARKETING_VERSION` in `Config/Shared.xcconfig`; the
build number is the workflow's run number.
