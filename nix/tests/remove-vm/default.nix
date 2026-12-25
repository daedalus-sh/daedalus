# Daedalus put on a clean Debian and taken off again, with everything on the
# computer listed before and after: files, jobs, accounts, programs, mounts,
# the firewall and the network (list.sh). Debian and not NixOS, because a
# NixOS has its apps and Daedalus from its own configuration and neither is
# removed by a command there.
#
# The agent is this tree's, started from a copy as install.sh puts it; the
# store it is linked against is shared with the VM, read-only, and is no part
# of the list. The registry the test's app comes from is in that store too.
#
# Not a flake check (no VM builds in CI):
# `nix build --no-link .#vmtest-remove -L`.
{ pkgs, agent }:
let
  inherit (pkgs) lib;
  images = import ../parts-vm-image.nix { inherit pkgs; };

  debian = pkgs.vmTools.diskImageFuns.debian13x86_64 {
    size = 8192;
    extraPackages = [
      "systemd"
      "systemd-sysv"
      "init"
      "udev"
      "libpam-systemd"
      "dbus"
      "dbus-user-session"
      "sudo"
      "kmod"
      "iproute2"
      "nftables"
      "procps"
      "podman"
      "uidmap"
      "passt"
      "netavark"
      "aardvark-dns"
      "crun"
      "conmon"
      "initramfs-tools"
      "linux-image-amd64"
    ];
  };
  # What a person's computer has, and the door the test comes in by: a step of
  # its own, so that a change here does not install Debian again.
  disk = pkgs.vmTools.runInLinuxVM (
    pkgs.runCommand "debian-of-a-person"
      {
        memSize = 1024;
        preVM = ''
          mkdir -p $out
          diskImage=$out/disk-image.qcow2
          cp --no-preserve=mode ${debian}/disk-image.qcow2 $diskImage
        '';
      }
      ''
        mkdir /mnt
        ${pkgs.util-linux}/bin/mount /dev/vda /mnt
        for d in proc dev sys; do
          ${pkgs.util-linux}/bin/mount --rbind /$d /mnt/$d
        done
        cp ${./setup.sh} /mnt/setup.sh
        PATH=/usr/bin:/bin:/usr/sbin:/sbin ${pkgs.coreutils}/bin/chroot /mnt /bin/sh /setup.sh
        rm /mnt/setup.sh
        cp /mnt/boot/vmlinuz-* $out/kernel
        cp /mnt/boot/initrd.img-* $out/initrd
        ${pkgs.util-linux}/bin/umount -R /mnt
      ''
  );

  plan = pkgs.writeText "plan.json" (
    builtins.toJSON {
      version = 3;
      machine = "desk";
      timezone = "Europe/Lisbon";
      homes.board = 1;
      apps.board = {
        name = "Board";
        icon = "x";
        folders = {
          rows = {
            kind = "state";
            owner = "board";
            user = 70;
          };
          films = {
            kind = "library";
            owner = "board";
          };
        };
        runs.database = {
          image = images.plain.reference;
          environment = { };
          arguments = [ "rows" ];
          mounts = [
            {
              folder = "rows";
              target = "/data";
            }
            {
              folder = "films";
              target = "/films";
            }
          ];
        };
        addresses = { };
      };
    }
  );

  registry = pkgs.writeText "registry.yml" ''
    version: 0.1
    storage:
      filesystem:
        rootdirectory: /run/test/registry
    http:
      addr: 127.0.0.1:5000
  '';
in
pkgs.testers.runNixOSTest {
  name = "remove";
  skipTypeCheck = true;
  skipLint = true;
  # The one computer is no NixOS: the script starts it itself.
  nodes = { };
  testScript =
    lib.concatStrings (
      lib.mapAttrsToList (k: v: "${k} = ${builtins.toJSON "${v}"}\n") {
        QEMU = "${pkgs.qemu_test}/bin";
        DISK = "${disk}/disk-image.qcow2";
        KERNEL = "${disk}/kernel";
        INITRD = "${disk}/initrd";
        AGENT = lib.getExe' agent "daedalus-agent";
        LIST = ./list.sh;
        PLAN = plan;
        REGISTRY = "${lib.getExe' pkgs.distribution "registry"} serve ${registry}";
        PUSH = "${pkgs.skopeo}/bin/${images.plain.push}";
        CURL = lib.getExe pkgs.curl;
      }
    )
    + builtins.readFile ./test.py;
}
