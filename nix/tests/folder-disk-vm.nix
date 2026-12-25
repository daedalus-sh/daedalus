# A VM test of an app whose folder is on a disk of its own (9.3): the disk is an
# image file on a loop device, made and thrown away in the VM. The app waits
# while the disk is away, while another one is in its place and while the
# folder is not on it; it says so in a person's words; nothing is made or
# changed in the person's folder; and it starts by itself when the disk is back.
#
# Twice, as a computer runs apps in one of two ways: a NixOS host's own
# check and unit words (platform/podman.nix) around a stand-in for MeTube, and
# the agent's rootless podman (agent/src/node/containers/) with a plan given to
# it by root and an image from a registry inside the VM.
#
# Not a flake check (no VM builds in CI). Run it by hand:
# `nix build --no-link .#vmtest-folder-disk -L`.
{
  pkgs,
  host,
  agent,
}:
let
  inherit (pkgs) lib;
  disk = "0b1c2d3e-0000-4000-8000-000000000001";
  other = "0b1c2d3e-0000-4000-8000-000000000002";
  inherit
    (
      (host.extendModules {
        modules = [
          {
            fleet.places.metube.downloads = {
              owner = "person:alice";
              at = "/mnt/films/seen";
              inherit disk;
            };
          }
        ];
      })
    )
    config
    ;
  real = config.systemd.services.podman-metube;
  # `mkBefore` puts it first; the rest is podman's, for the real image.
  check = lib.head (lib.splitString "\n" real.preStart);
  image = pkgs.dockerTools.buildImage {
    name = "sleeper";
    tag = "latest";
    copyToRoot = [ pkgs.busybox ];
    config.Cmd = [
      "sleep"
      "86400"
    ];
  };
  plan = pkgs.writeText "plan.json" (
    builtins.toJSON {
      version = 3;
      machine = "desk";
      timezone = "Europe/Lisbon";
      homes = {
        films = 1;
        notes = 1;
      };
      apps =
        let
          app = folder: {
            name = "Films";
            icon = "x";
            folders.films = folder;
            runs.web = {
              image = "localhost:5000/sleeper@DIGEST";
              environment = { };
              mounts = [
                {
                  folder = "films";
                  target = "/films";
                }
              ];
            };
            addresses = { };
          };
        in
        {
          films = app {
            kind = "library";
            owner = "person:alice";
          };
          notes = app {
            kind = "state";
            owner = "notes";
            user = 70;
          };
        };
    }
  );
in
assert lib.hasSuffix "-disks-are-here" check;
pkgs.testers.runNixOSTest {
  name = "folder-disk";
  nodes.machine = {
    virtualisation = {
      memorySize = 3072;
      diskSize = 4096;
      podman.enable = true;
    };
    environment.systemPackages = [
      agent
      pkgs.skopeo
      pkgs.jq
      pkgs.acl
    ];
    # The agent finds its tools where a plain Linux has them, and so does
    # what it starts for the apps' user.
    systemd.tmpfiles.rules =
      map (t: "L+ /usr/bin/${t} - - - - /run/current-system/sw/bin/${t}") [
        "mkdir"
        "chown"
        "test"
        "setpriv"
      ]
      ++ [ "d /mnt/films 0755 root root" ]
      # The file its installer writes; empty is every default.
      ++ [
        "d /var/lib/daedalus-agent 0755 root root -"
        "f /var/lib/daedalus-agent/config.toml 0600 root root -"
      ];
    services.dockerRegistry.enable = true;
    virtualisation.containers.registries.settings.registry = [
      {
        location = "localhost:5000";
        insecure = true;
      }
    ];
    systemd.services = {
      podman-metube = {
        wantedBy = [ "multi-user.target" ];
        preStart = check;
        script = "exec sleep infinity";
        unitConfig = {
          inherit (real.unitConfig) StartLimitIntervalSec WantsMountsFor;
        };
        serviceConfig = {
          inherit (real.serviceConfig) Restart;
          RestartSec = "2s";
        };
      };
      agent = {
        path = [
          "/run/wrappers"
          "/run/current-system/sw"
        ];
        serviceConfig = {
          ExecStart = "${lib.getExe' agent "daedalus-agent"} run";
          Restart = "always";
          ProtectHome = "read-only";
          PrivateTmp = true;
        };
      };
    };
  };
  testScript = ''
    import json

    DISK, OTHER = "${disk}", "${other}"
    AT = "/mnt/films/seen"
    AWAY = f"Waiting for the disk with {AT}. Connect it, and the app starts by itself."
    GONE = f"The disk is here, but the folder {AT} is not on it."

    def make(name, uuid):
        machine.succeed(
            f"truncate -s 64M /root/{name}",
            f"mkfs.ext4 -q -U {uuid} /root/{name}",
        )

    def attach(name):
        loop = machine.succeed(f"losetup --find --show /root/{name}").strip()
        machine.succeed("udevadm settle", f"mount {loop} /mnt/films")

    def detach():
        machine.succeed("umount /mnt/films", "losetup --detach-all", "udevadm settle")

    def nothing_made():
        machine.fail(f"test -e {AT}")

    make("films", DISK)
    make("other", OTHER)
    attach("films")
    machine.succeed(f"mkdir {AT}", f"echo mine > {AT}/film", f"chown -R 1234:1234 {AT}")
    detach()

    def nixos_waits(words):
        machine.succeed("systemctl restart --no-block podman-metube; journalctl --rotate; journalctl --vacuum-time=1s")
        machine.wait_until_succeeds(f"journalctl -u podman-metube | grep -F '{words}'", timeout=30)
        machine.fail("systemctl is-active podman-metube")

    with subtest("NixOS: the app waits for its disk and nothing else does"):
        machine.wait_for_unit("multi-user.target")
        nixos_waits(AWAY)
        nothing_made()
        # A folder of that name on the disk below is not it.
        machine.succeed(f"mkdir {AT}")
        nixos_waits(AWAY)
        machine.succeed(f"rmdir {AT}")
        attach("other")
        machine.succeed(f"mkdir {AT}")
        nixos_waits(AWAY)
        machine.succeed(f"rmdir {AT}")
        detach()
        attach("films")
        machine.succeed(f"mv {AT} /mnt/films/away")
        nixos_waits(GONE)
        nothing_made()
        machine.succeed(f"mv /mnt/films/away {AT}")
        machine.wait_until_succeeds("systemctl is-active podman-metube", timeout=30)

    def containers():
        return json.loads(machine.succeed("daedalus-agent containers status"))

    def running(app):
        found = [a for a in containers()["apps"] if a["id"] == app]
        return bool(found) and all(r["running"] for r in found[0]["runs"])

    def waits(words):
        def there(_):
            r = containers()
            print(r)
            return any(a["id"] == "films" and (a["waiting"] or "").startswith(words)
                       and not a["runs"][0]["running"] for a in r["apps"])
        retry(there, timeout_seconds=100)
        assert running("notes"), "the other app stopped too"

    with subtest("agent: a plan with a person's folder needs its place"):
        machine.wait_for_open_port(5000)
        machine.succeed(
            "skopeo copy --insecure-policy --dest-tls-verify=false docker-archive:${image} docker://localhost:5000/sleeper:latest"
        )
        digest = machine.succeed(
            "skopeo inspect --tls-verify=false docker://localhost:5000/sleeper:latest | jq -r .Digest"
        ).strip()
        machine.succeed(f"sed 's/DIGEST/{digest}/g' ${plan} > /root/plan.json")
        machine.succeed("systemctl start agent")
        machine.wait_until_succeeds("daedalus-agent containers status", timeout=60)
        machine.succeed("daedalus-agent containers on")
        said = machine.fail("daedalus-agent containers check /root/plan.json 2>&1")
        assert "nobody has said where alice's folder is on this computer" in said, said
        print(machine.succeed(f"daedalus-agent containers place films films {AT}"))
        said = machine.fail("daedalus-agent containers apply /root/plan.json 2>&1")
        assert "sudo setfacl" in said, said
        # As it says, by the person's own hand.
        machine.succeed(said[said.index("setfacl"):].split(". Nothing")[0])
        print(machine.succeed("daedalus-agent containers apply /root/plan.json"))
        assert running("films") and running("notes")

    with subtest("agent: the app waits while its disk is away or is not the one"):
        machine.succeed("systemctl stop podman-metube", "umount --lazy /mnt/films")
        waits(AWAY)
        nothing_made()
        machine.succeed("losetup --detach-all", "udevadm settle")
        attach("other")
        machine.succeed(f"mkdir {AT}")
        waits(AWAY)
        assert machine.succeed(f"ls {AT}") == ""
        machine.succeed(f"rmdir {AT}")
        detach()
        waits(AWAY)

    with subtest("agent: it starts by itself when the disk is back, untouched"):
        attach("films")
        retry(lambda _: running("films"), timeout_seconds=100)
        assert machine.succeed(f"stat -c %u:%g {AT}/film").strip() == "1234:1234"
        assert machine.succeed(f"cat {AT}/film").strip() == "mine"
        machine.succeed("daedalus-agent containers off")
        machine.wait_until_succeeds(f"test -e {AT}/film", timeout=10)
  '';
}
