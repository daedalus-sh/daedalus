# What NixOS found on the machine when it was installed. This one is the least
# an evaluation needs: a disk and a boot loader. The root is on ZFS, hence the
# hostId.
{
  fileSystems."/" = {
    device = "tank/root";
    fsType = "zfs";
  };
  boot.loader.systemd-boot.enable = true;
  networking.hostId = "8425e349";
}
