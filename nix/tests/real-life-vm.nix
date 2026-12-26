# A computer in real life (Daedalus 1.0 card 10.10), for real: Memos with its
# database runs on `studio`, put there by a home (put-app-vm.nix). Each part of
# both is killed, an app keeps crashing, both disks of studio are really full,
# it sleeps through nine hours and wakes up on another network, and the power
# goes while several things are being changed at once. Each time everything
# comes back alone, with what it kept.
#
# Not a flake check (no VM builds in CI). Run it by hand:
# `nix build --no-link .#vmtest-real-life -L`.
args:
import ./put-app-vm.nix (
  args
  // {
    name = "real-life";
    asks = ./real-life-vm.py;
    more.studio.virtualisation = {
      # The apps' data has a disk of its own, so each can be full alone.
      emptyDiskImages = [ 6144 ];
      fileSystems."/var/lib/daedalus-apps" = {
        device = "/dev/vdb";
        fsType = "ext4";
        autoFormat = true;
      };
    };
  }
)
