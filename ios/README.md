# Daedalus for iPhone and iPad

The box in your pocket: is it healthy, what is behind, what is every machine and every Claude session
doing, and the buttons for the things worth doing from a sofa. The "Daedalus" tab holds the box's own
screens, the ones a browser shows: files of this app, drawn in one web view.

## How it reaches the box

The app is a **light node** of the box. Pairing (a QR code from Settings › Machines, six digits to compare, the owner's approval) gives it:

- a WireGuard client of the box, confined to two ports, that the app runs **inside itself**. No VPN
  profile and no Network Extension: nothing else on the device uses the tunnel, and the app works
  whether or not the device is on a VPN;
- a node key, with which it links to the controller like every machine and reports itself (battery, OS
  version, model, storage, app version): every minute while it is open, and closed, when iOS grants a
  background refresh (a few times a day, never after the app is swiped away) or its watch hands it a
  fresh reading;
- an API token for `/api/v1`, the box's API for this app.

```
SwiftUI ── URLSession ── loopback CONNECT proxy ─┐
                                                 ├─ smoltcp TCP ─ WireGuard ─ UDP ─▶ the box
node link (the agent's protocol, pinned TLS) ────┘        <LAN address>:443 and the controller's port
```

The "Daedalus" tab goes the same way: its page has no network of its own. It asks the app for an action by
name, and the app checks the name, adds this device's token and sends it (`PageShell`, `PageDoor`). A device
that joined before an owner's approval was asked for (2026-12-22) has a token for `/api/v1` alone and must
pair again to open that tab.

Everything below the Swift line is Rust: `core/` is a small library over `agent/core`, the crate the
agent itself is built from. The contract with the box is [`docs/api.md`](docs/api.md).

## Layout

| Path | What |
|---|---|
| `Daedalus/`, `Daedalus.xcodeproj`, `Config/` | The thin app target: `@main`, assets, identity (`App.xcconfig`) |
| `Packages/DaedalusKit/Sources/DaedalusFeature/Core/` | Pure logic, Foundation only: the API, the contract's types, the pair link, a join's requests |
| `Packages/DaedalusKit/Sources/DaedalusFeature/` | `Box` (pairing, transport, calls), `NodeCore` (the Rust library), `PageShell` (the web view and what its page may do), the screens |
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
Swift toolchain. The screens are compiled by CI's Mac alone.

## Releasing

`.github/workflows/ios.yml` builds and tests every push that touches `ios/` or `agent/core/`.
A change to `ui/` alone starts nothing: it reaches the phone with the next such push, or a run by hand.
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
