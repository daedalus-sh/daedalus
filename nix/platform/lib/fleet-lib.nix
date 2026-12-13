# platform/lib/fleet-lib — pure helpers shared across the platform layer,
# as a by-path library (`*-lib.nix` files are never listed in a module
# import list; consumers import this by path). Owner of the
# bridge-membership spec syntax, consumed by podman.nix (flag
# injection) and isolation.nix (isolation assertions), and of the
# image-pin parse (podman.nix, export.nix).

{ lib }:

rec {
  # A bridgeMemberships element is "<bridge>" or "<bridge>:<suffix>"
  # ("nextcloud:alias=redis"); the part before the first ":" names the
  # bridge, anything after it passes through to podman's --network
  # option syntax.
  bridgeOf = spec: lib.head (lib.splitString ":" spec);
  networkFlag =
    spec:
    let
      bridge = bridgeOf spec;
      suffix = lib.removePrefix bridge spec;
    in
    "--network=${bridge}-net${suffix}";

  # A `repo:tag@sha256:…` image pin as its parts, or null for any other
  # shape. The one parse every reader of a pin shares — the container pins
  # (platform/export.nix `fleet.imagePins`), the hand-moved ones
  # (`fleet.manualPins`) and mkLocalImage's default tag — so the freshness
  # probe, the dashboard and the update agent cannot disagree about what a
  # pin is. `image` is the tag ref without the digest: what a registry is
  # asked about.
  parsePin =
    ref:
    let
      m = builtins.match "(.*):([^@:]+)@(sha256:[0-9a-f]+)" ref;
    in
    if m == null then
      null
    else
      {
        image = "${builtins.elemAt m 0}:${builtins.elemAt m 1}";
        repo = builtins.elemAt m 0;
        tag = builtins.elemAt m 1;
        digest = builtins.elemAt m 2;
      };

  # What the engine lays over every oci-container unit (podman.nix,
  # mkContainerOverride, and the VM test that proves it,
  # nix/tests/container-unit-vm). The unit itself is the one oci-containers
  # ships: Type=notify, NotifyAccess=all, Delegate=true and
  # `--sdnotify=conmon`, so conmon is the main process and systemd sees the
  # container die. The container stays in a libpod scope of the operator's
  # user manager, where the per-container exporter reads it.
  #
  # Restart=always, not upstream's on-failure: a container is a service and
  # none on the box is meant to exit, so one that ends with 0 comes back too,
  # and so does one SIGKILLed (137, an OOM kill among them), which
  # SuccessExitStatus below would otherwise make a clean exit. A stop by
  # systemd is never restarted, so `systemctl stop podman-<name>` is how to
  # keep a container down; a bare `podman stop` is a death like any other.
  #
  # SuccessExitStatus: the stop's SIGTERM ends most containers with 143, or
  # 137 when podman's timeout kills them, and many Node and Python apps with 1
  # (measured on the reference host); without it every deliberate stop
  # leaves a `failed` unit behind. A death with one of these is restarted
  # all the same (Restart=always).
  #
  # RestartSec 15 s with podman.nix's start limit (20 in 10 minutes) is the
  # headroom a first boot needs while pg's tenants wait for it.
  containerServiceConfig = {
    Restart = lib.mkForce "always";
    RestartSec = "15s";
    SuccessExitStatus = "1 137 143";
  };
}
