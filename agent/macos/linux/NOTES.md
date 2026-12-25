# Measured: the small Linux on a Mac

2026-12-25, a MacBook Pro M5 Max with 48 GB, macOS 27.2, on which other work was
going on. The image of `image.sh`, 4 processors, 4 GB, a new data disk each time.

## The disk settings, and libkrun beside Apple's library

"Trial" is the trial's `automatic` caching, "ours" is `cached`; both with `full`
writes. libkrun is its main branch at `04d1f05` with `SyncMode::Full`, with
gvproxy 0.9.1 as its network.

| | trial | ours | libkrun | libkrun `Replace` |
|---|---|---|---|---|
| start to the agent's first answer | 2.1 s | 2.0 s | 1.6 s | 1.6 s |
| Postgres, 8 clients, transactions a second (3 runs) | 834, 808, 827 | 832, 811, 815 | 836, 803, 835 | 841, 805, 829 |
| disk, write in order | 1950 MB/s | 4146 MB/s | 3933 MB/s | 3862 MB/s |
| disk, read in order | 3634 MB/s | 17748 MB/s | 18355 MB/s | 20259 MB/s |
| disk, 4 KB writes, each flushed | 156 /s | 161 /s | 126 /s | 183 /s |
| disk, 4 KB reads at random, 16 at once | 105k /s | 196k /s | 255k /s | 255k /s |
| the Mac reads from an app | 1.19 GB/s | 1.19 GB/s | 1.14 GB/s | 1.13 GB/s |
| an app reads from the Mac | 2.8 GB/s | 2.7 GB/s | 0.22 GB/s | 0.22 GB/s |
| memory: three apps, after 60 s | 1055 MB | 1063 MB | 729 MB | 695 MB |
| after the work, quiet for 60 s | 4037 MB | 4022 MB | 3432 MB | 3427 MB |
| 3 GB of files written | 4111 MB | 4107 MB | 3591 MB | 3608 MB |
| those files deleted, after 60 s | 4111 MB | 4107 MB | 3594 MB | **1153 MB** |
| the apps stopped, after 60 s | 4111 MB | 4107 MB | 3596 MB | 1133 MB |

- **`cached` with `full` writes costs nothing.** What must reach the disk is as
  slow as before, and the rest is faster. The reads are fast because the Mac
  has the file in its own memory: they say nothing of the disk.
- **`Replace` works**, but Linux must have let go of the memory first. Its file cache is
  memory in use to it, so quiet apps alone give nothing back.
- **Told to let go, it does.** After 3 GB of files were cached, `3000M` written to
  `memory.reclaim` of the apps' user: libkrun with `Replace` went from 3222 to
  297 MB; Apple's library stayed at 3589 MB.
- libkrun's disk and the way in are as fast. The way out is not: 0.22 GB/s
  through gvproxy. That is still more than a gigabit line.

So on Apple's library the memory is gone until the Linux stops, which is what
the agent says on screen. On libkrun a quiet Mac could have most of it back.
What a change would still need: a network program beside it (gvproxy is 27 MB) or
Apple's vmnet, the right `com.apple.security.hypervisor`, a released 2.0, and a
trial of shared folders, sleep and a hard kill, which were not tried on it. The image
and the agent inside ran on it unchanged.

## The whole of it (`e2e.sh`)

| | |
|---|---|
| two apps from nothing, all downloads (the Linux from this Mac) | 47 s |
| killed hard while rows are written, three times: apps back | 4.3, 3.3, 3.2 s |
| rows answered / lost | 900 / 0 |
| another image: apps back | 14 s |
| an image that does not start: the last one back | 117 s, 90 of them waiting for it |
| the last app gone: the Linux stopped | 1 s |
| the image, to download / unpacked | 96 MB / 636 MB |

## How

- Work: nginx, Postgres 17 and Miniflux in rootless podman; `pgbench -s 20`,
  `-c 8 -j 4 -T 20` three times; fio with 2 GB and `--direct=1`; a file of 2 GB read
  over the way every visit takes (vsock), and one read from a server on the Mac.
- Memory: `footprint` of the process that is the machine. `ps` says more for a
  `cached` disk (7.6 GB): it counts the Mac's own cache of the file, which macOS
  takes back when it needs it.
- One run of each, in the order ours, `Replace`, trial, libkrun.
- libkrun: a program of 35 lines over its Rust library, built with cargo alone.

## Not tried

A Mac asleep for a night, a Mac with 8 GB, an external disk, another computer on the
home network (from the Mac itself its own addresses do not answer), an Intel Mac.
