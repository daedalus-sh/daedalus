# A VM test of the container unit (fleet-lib's containerServiceConfig, laid
# over the unit oci-containers ships) under the host's own nixpkgs: rootless
# podman as a lingering user, one oci-container, and a oneshot ordered After=
# it, as the box's dependants are.
#
# The unit is the shipped one (Type=notify, NotifyAccess=all, Delegate=true,
# `--sdnotify=conmon`): conmon is its main process, so systemd sees the
# container die. What the engine adds, and what is asserted:
#   - it starts, rootless, and the dependant starts after it;
#   - conmon sits in the system unit and the container itself in a libpod
#     scope of the user manager, the path the per-container exporter reads;
#   - killed (podman kill, SIGKILL to its pid 1 from the host) or exiting by
#     itself with 0, it comes back under a new id (Restart=always);
#   - `systemctl stop` ends `inactive`, not `failed` (SuccessExitStatus: the
#     stop's SIGTERM ends a container with 143, or 137 after the timeout),
#     and nothing starts it again.
# Measured on 26.11 in wave 0.13 of the Daedalus 1.0 plan: back about 1.5 s
# after the death with upstream RestartSec; the engine's 15 s adds to that.
#
# Not a flake check (the operator's rule: no VM builds in CI). Run it by hand
# after a nixpkgs bump: `nix build .#vmtest-container-unit -L`.
{ pkgs }:
let
  inherit (pkgs) lib;
  inherit (import ../../platform/lib/fleet-lib.nix { inherit lib; }) containerServiceConfig;
  # `sleep` as pid 1 ignores SIGTERM, so a stop waits for podman's timeout and
  # ends with 137; the file lets the test make the container exit 0 at will.
  image = pkgs.dockerTools.buildImage {
    name = "sleeper";
    tag = "latest";
    copyToRoot = [ pkgs.busybox ];
    config.Cmd = [
      "sh"
      "-c"
      "while [ ! -e /exit ]; do sleep 1; done"
    ];
  };
in
pkgs.testers.runNixOSTest {
  name = "container-unit";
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
      containers.box = {
        image = "sleeper:latest";
        imageFile = image;
        podman.user = "alice";
      };
    };
    systemd.services.podman-box = {
      serviceConfig = containerServiceConfig // {
        # 15 s is the box's; 2 s keeps the test short.
        RestartSec = lib.mkForce "2s";
      };
      after = [ "user@1000.service" ];
      wants = [ "user@1000.service" ];
    };
    systemd.services.after-box = {
      wantedBy = [ "multi-user.target" ];
      after = [ "podman-box.service" ];
      wants = [ "podman-box.service" ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = "${pkgs.coreutils}/bin/true";
      };
    };
  };
  testScript = ''
    import time

    PROPS = "ActiveState,SubState,Result,MainPID,NRestarts,Type,Delegate,NotifyAccess,Restart"

    def show():
        out = machine.succeed(f"systemctl show podman-box -p {PROPS}")
        print(out.replace("\n", " "))
        return dict(l.split("=", 1) for l in out.splitlines())

    def ctr():
        # The running container's id, or "" when none is up.
        return machine.succeed("su - alice -c 'podman ps --filter name=^box$ -q'").strip()

    def cgroup(pid):
        return machine.succeed(f"cut -d: -f3 /proc/{pid}/cgroup").strip()

    def cpid():
        return machine.succeed("su - alice -c \"podman inspect -f '{{.State.Pid}}' box\"").strip()

    machine.wait_for_unit("user@1000.service")

    with subtest("the unit starts, conmon is its main PID, its dependant starts"):
        machine.wait_for_unit("podman-box.service", timeout=240)
        machine.wait_for_unit("after-box.service", timeout=60)
        s = show()
        assert s["Type"] == "notify" and s["Delegate"] == "yes" and s["NotifyAccess"] == "all", s
        assert s["Restart"] == "always", s
        assert s["ActiveState"] == "active" and s["SubState"] == "running", s
        assert machine.succeed(f"cat /proc/{s['MainPID']}/comm").strip() == "conmon"
        assert ctr() != ""
        assert cgroup(s["MainPID"]) == "/system.slice/podman-box.service", cgroup(s["MainPID"])
        assert cgroup(cpid()).startswith("/user.slice/user-1000.slice/user@1000.service/user.slice/libpod-"), cgroup(cpid())

    def end_and_watch(how, cmd):
        before = show()
        old_id = ctr()
        t0 = time.monotonic()
        machine.succeed(cmd)
        back = None
        while time.monotonic() - t0 < 90:
            s = show()
            cid = ctr()
            if (int(s["NRestarts"]) > int(before["NRestarts"]) and s["ActiveState"] == "active"
                    and s["MainPID"] not in ("0", before["MainPID"]) and cid and cid != old_id):
                back = time.monotonic() - t0
                break
            time.sleep(0.5)
        print(f"{how}: back after {back} s; container {old_id} -> {cid}")
        assert back is not None, f"{how}: systemd did not bring the container back within 90 s: {s}"

    with subtest("podman kill: systemd restarts it"):
        end_and_watch("podman-kill", "su - alice -c 'podman kill box'")

    with subtest("SIGKILL to the container's pid 1: systemd restarts it"):
        end_and_watch("sigkill-pid1", f"kill -KILL {cpid()}")

    with subtest("the container exits 0 by itself: systemd restarts it"):
        end_and_watch("exit-0", "su - alice -c 'podman exec box touch /exit'")

    with subtest("systemctl stop: inactive, not failed, and it stays down"):
        machine.succeed("systemctl stop podman-box")
        s = show()
        assert s["ActiveState"] == "inactive", s
        time.sleep(10)
        assert ctr() == "", "the container came back after a stop"
        assert show()["ActiveState"] == "inactive"
        machine.succeed("systemctl start podman-box")
        machine.wait_until_succeeds("su - alice -c 'podman ps --filter name=^box$ -q' | grep -q .", timeout=60)
  '';
}
