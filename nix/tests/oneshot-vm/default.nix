# A VM test of the container unit shape (fleet-lib's containerServiceConfig)
# under the host's own nixpkgs: rootless podman as a lingering user, one
# oci-container per variant, and a oneshot ordered After= each.
#
#   engine    — containerServiceConfig as podman.nix applies it: the unit must
#               reach `active` and its dependant must start. Then its
#               container is killed: the unit stays `active` with no
#               container behind it (nothing watches it — the gap the
#               container-revive sweep exists to cover).
#   before    — the override as it was before 26.05 (Type forced, Delegate and
#               NotifyAccess left to upstream): the test asserts it HANGS —
#               `activating`, conmon adopted as the main PID, the dependant
#               still waiting. If a nixpkgs bump makes it stop hanging, this
#               assertion says so and the comment in fleet-lib can be revisited.
#   standard  — the unit oci-containers ships, untouched (Type=notify,
#               NotifyAccess=all, Delegate=true, `--sdnotify=conmon`), run
#               rootless the same way. Its container is killed twice (podman
#               kill, then SIGKILL to its pid 1 from the host): each time
#               systemd must see conmon exit, count a restart and bring the
#               container back under a new id, and its dependant must have
#               started like the engine's. Measured on 26.11: back in about
#               1.5 s each (conmon exits 137, Restart=on-failure, upstream
#               RestartSec). conmon sits in the system unit; the container
#               itself stays in a libpod scope of the user manager, as under
#               `engine`. Not exercised: a container that exits 0, which
#               Restart=on-failure would leave down.
#
# Not a flake check (the operator's rule: no VM builds in CI). Run it by hand
# after a nixpkgs bump: `nix build .#vmtest-oneshot -L`.
{ pkgs }:
let
  inherit (pkgs) lib;
  inherit (import ../../platform/lib/fleet-lib.nix { inherit lib; }) containerServiceConfig;
  image = pkgs.dockerTools.buildImage {
    name = "sleeper";
    tag = "latest";
    copyToRoot = [ pkgs.busybox ];
    config.Cmd = [
      "sleep"
      "infinity"
    ];
  };
  # The [Service] each variant lays over the oci-containers unit; `standard`
  # lays nothing.
  variants = {
    engine = containerServiceConfig;
    before = {
      Type = lib.mkForce "oneshot";
      RemainAfterExit = true;
      Restart = lib.mkForce "on-failure";
      RestartSec = "15s";
    };
    standard = { };
  };
in
pkgs.testers.runNixOSTest {
  name = "oneshot-container-units";
  nodes.machine = {
    virtualisation.memorySize = 2048;
    virtualisation.podman.enable = true;
    users.users.alice = {
      isNormalUser = true;
      uid = 1000;
      linger = true;
      autoSubUidGidRange = true;
    };
    virtualisation.oci-containers = {
      backend = "podman";
      containers = lib.mapAttrs (_: _: {
        image = "sleeper:latest";
        imageFile = image;
        podman.user = "alice";
      }) variants;
    };
    systemd.services = lib.mkMerge [
      (lib.mapAttrs' (
        n: serviceConfig:
        lib.nameValuePair "podman-${n}" {
          inherit serviceConfig;
          after = [ "user@1000.service" ];
          wants = [ "user@1000.service" ];
        }
      ) variants)
      (lib.mapAttrs' (
        n: _:
        lib.nameValuePair "after-${n}" {
          wantedBy = [ "multi-user.target" ];
          after = [ "podman-${n}.service" ];
          wants = [ "podman-${n}.service" ];
          serviceConfig = {
            Type = "oneshot";
            RemainAfterExit = true;
            ExecStart = "${pkgs.coreutils}/bin/true";
          };
        }
      ) variants)
    ];
  };
  testScript = ''
    import time

    PROPS = "ActiveState,SubState,Result,MainPID,NRestarts,Type,Delegate,NotifyAccess"

    def show(unit):
        out = machine.succeed(f"systemctl show {unit} -p {PROPS}")
        print(unit, out.replace("\n", " "))
        return dict(l.split("=", 1) for l in out.splitlines())

    def ctr(name):
        # The running container's id, or "" when none is up.
        return machine.succeed(f"su - alice -c 'podman ps --filter name=^{name}$ -q'").strip()

    def cgroup(pid):
        return machine.succeed(f"cut -d: -f3 /proc/{pid}/cgroup").strip()

    machine.wait_for_unit("user@1000.service")

    with subtest("engine: the unit starts, its dependant starts"):
        machine.wait_for_unit("podman-engine.service", timeout=240)
        machine.wait_for_unit("after-engine.service", timeout=60)
        s = show("podman-engine")
        assert s["MainPID"] == "0", s
        assert ctr("engine") != ""

    with subtest("before: the pre-26.05 override hangs in activating"):
        machine.wait_until_succeeds("su - alice -c 'podman ps --filter name=^before$ -q' | grep -q .", timeout=240)
        time.sleep(30)
        s = show("podman-before")
        assert s["ActiveState"] == "activating", s
        comm = machine.succeed(f"cat /proc/{s['MainPID']}/comm").strip()
        assert comm == "conmon", comm
        assert show("after-before")["ActiveState"] == "inactive"
        print(machine.succeed("systemctl list-jobs --no-legend --plain"))
        print(machine.succeed("for p in $(pgrep -x conmon); do cut -d: -f3 /proc/$p/cgroup; done"))

    with subtest("standard: the shipped unit runs rootless, conmon is its main PID"):
        machine.wait_for_unit("podman-standard.service", timeout=240)
        machine.wait_for_unit("after-standard.service", timeout=60)
        s = show("podman-standard")
        assert s["Type"] == "notify" and s["Delegate"] == "yes" and s["NotifyAccess"] == "all", s
        assert s["ActiveState"] == "active" and s["SubState"] == "running", s
        assert machine.succeed(f"cat /proc/{s['MainPID']}/comm").strip() == "conmon"
        assert ctr("standard") != ""
        cpid = machine.succeed("su - alice -c \"podman inspect -f '{{.State.Pid}}' standard\"").strip()
        # conmon moves into the system unit (Delegate=true); the container
        # itself stays in a libpod scope of the user manager, where it is
        # under the engine kind too.
        assert cgroup(s["MainPID"]) == "/system.slice/podman-standard.service", cgroup(s["MainPID"])
        print("standard container cgroup:", cgroup(cpid))
        assert cgroup(cpid).startswith("/user.slice/user-1000.slice/user@1000.service/user.slice/libpod-"), cgroup(cpid)
        epid = machine.succeed("su - alice -c \"podman inspect -f '{{.State.Pid}}' engine\"").strip()
        print("engine container cgroup:", cgroup(epid))
        assert cgroup(epid).startswith("/user.slice/user-1000.slice/user@1000.service/user.slice/libpod-"), cgroup(epid)

    def kill_and_watch(how, cmd):
        before = show("podman-standard")
        old_id = ctr("standard")
        old_main = before["MainPID"]
        t0 = time.monotonic()
        machine.succeed(cmd)
        seen = set()
        back = None
        while time.monotonic() - t0 < 90:
            s = show("podman-standard")
            seen.add(s["ActiveState"] + "/" + s["SubState"])
            cid = ctr("standard")
            if (int(s["NRestarts"]) > int(before["NRestarts"]) and s["ActiveState"] == "active"
                    and s["MainPID"] not in ("0", old_main) and cid and cid != old_id):
                back = time.monotonic() - t0
                break
            time.sleep(0.5)
        print(f"standard/{how}: states seen {sorted(seen)}; back after {back} s; "
              f"NRestarts {before['NRestarts']} -> {s['NRestarts']}; container {old_id} -> {cid}")
        assert back is not None, f"{how}: systemd did not bring the container back within 90 s: {s}"

    with subtest("standard: podman kill — systemd restarts it"):
        kill_and_watch("podman-kill", "su - alice -c 'podman kill standard'")

    with subtest("standard: SIGKILL to the container's pid 1 — systemd restarts it"):
        pid = machine.succeed("su - alice -c \"podman inspect -f '{{.State.Pid}}' standard\"").strip()
        kill_and_watch("sigkill-pid1", f"kill -KILL {pid}")

    with subtest("engine: the forced oneshot stays green with no container"):
        machine.succeed("su - alice -c 'podman kill engine'")
        time.sleep(30)
        s = show("podman-engine")
        assert s["ActiveState"] == "active" and s["NRestarts"] == "0", s
        assert ctr("engine") == "", "engine's container came back by itself"
        assert show("after-engine")["ActiveState"] == "active"
  '';
}
