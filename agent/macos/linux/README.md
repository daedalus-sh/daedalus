# The small Linux that runs apps on a Mac

Podman needs a Linux, so on a Mac the agent keeps one: hidden, small, and only
while an app needs it. A person installs nothing and is asked nothing for it.

```
the agent (root, launchd)          the Mac's side: what should run, the ports,
  node/containers/                 the secrets, the places
  os/macos/containers.rs           podman, asked over a socket
  os/macos/linux.rs                the image, the machine started and stopped
        │ commands (helper.swift's header)
daedalus-agent-linux               the machine: Apple's Virtualization library,
  helper.swift                     a job of the person's own session
        │ vsock 1024 (calls), 1026 (visits)
daedalus-agent inside              in the Linux: podman, folders, the clock
  os/linux/inside.rs
```

| file | what |
|------|------|
| `helper.swift`, `helper.sh` | the machine program; compiled and signed, with `entitlements.plist` |
| `image.sh` | makes the Linux: Debian 13 as it was on one day, podman, the agent |
| `pin.json` | the image this agent brings, by its SHA-256 |
| `e2e.sh`, `e2e/` | everything on a real Mac, from nothing to nothing |
| `NOTES.md` | what was measured, and how |

## What holds

- **The system is replaced, the data never.** Each start is from a fresh copy of
  the image. What the apps have is on a second disk, `own/data.img`, made once.
- **Written means written.** Both disks are `cached` with `full` writes: what a
  database was told is on the disk is on the disk. Never `automatic`.
- **No port on the Mac.** The agent's front reaches an app through a socket file
  of the machine program, which carries each connection over vsock. The Linux has the Mac's network to go out by, behind
  its address translation, so nothing on the home network reaches in.
- **Only folders that were picked.** Never a home whole, never its `Library`. Each has
  one of 16 places in the machine, so picking one more disturbs no running app.
- **The clock** is given on waking and every minute.
- **One image runs or the one before it does.** Another fingerprint is another
  image. One that does not come up is refused and the last one runs again.

## Remove

`containers off` removes all but the disk with what the apps kept, if they kept
anything. `containers remove-all --sure` (root) removes that too, with the secrets and the
places. `uninstall` does what `off` does.

## A new image

When Debian has security updates move `snapshot` and `SOURCE_DATE_EPOCH` in
`image.sh`; when `calls.rs`'s `PROTOCOL` changes a new image is needed as well.

1. Merge, then push a tag `mac-linux-v<n>`: `.github/workflows/mac-linux.yml`
   builds it twice, compares, and publishes a release that is not the latest.
2. Commit the pin the run prints as `pin.json`.
3. The next agent release brings it.

To try one that is not published: `image.sh` on an arm64 Debian, its `pin.json`
with a `url` as `<data>/linux-pin.json` on the Mac, `containers on`.
`e2e.sh IMAGE [IMAGE2]` does all of it in a folder of its own.
