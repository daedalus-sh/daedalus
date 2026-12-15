# Change a portless tenant's namespace under the real NixOS switch logic.
{ pkgs }:
let
  inherit (pkgs) lib;
  inherit (import ../platform/lib/fleet-lib.nix { inherit lib; }) containerServiceConfig;
  inherit (import ../platform/lib/fence.nix { inherit pkgs; }) lifecycle;
  image = pkgs.dockerTools.buildImage {
    name = "sample";
    tag = "latest";
    copyToRoot = [ pkgs.busybox ];
    config.Cmd = [
      "sleep"
      "3600"
    ];
  };
  policy =
    name:
    lifecycle {
      inherit name;
      runtimeDrain = true;
      tenants = [ ];
      load = pkgs.writeShellApplication {
        name = "ready";
        text = "true";
      };
    };
  owners = [
    "left"
    "right"
  ];
  base = {
    path = [ "/run/wrappers" ];
    after = [ "user@1000.service" ];
    wants = [ "user@1000.service" ];
    serviceConfig = containerServiceConfig;
  };
  common = {
    image = "sample:latest";
    imageFile = image;
    podman.user = "alice";
  };
in
pkgs.testers.runNixOSTest {
  name = "exit-move";
  nodes.machine =
    { config, ... }:
    let
      selected = config.testOwner;
      members = {
        moving = selected;
        fixed = "left";
        other = "right";
      };
    in
    {
      options.testOwner = lib.mkOption {
        type = lib.types.enum owners;
        default = "left";
      };
      config = {
        specialisation.moved.configuration.testOwner = "right";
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
          containers =
            lib.genAttrs owners (_: common // { extraOptions = [ "--network=none" ]; })
            // lib.mapAttrs (
              _: owner:
              common
              // {
                dependsOn = [ owner ];
                extraOptions = [ "--network=container:${owner}" ];
              }
            ) members;
        };
        systemd.services =
          lib.mapAttrs'
            (
              name: part:
              lib.nameValuePair "podman-${name}" (
                lib.mkMerge [
                  base
                  part
                ]
              )
            )
            (
              lib.genAttrs owners (name: (policy name).ownerService)
              // lib.mapAttrs (_: owner: (policy owner).tenantService) members
            );
      };
    };
  testScript = ''
    machine.wait_for_unit("multi-user.target")
    def sample():
        output = machine.succeed("su - alice -c \"podman inspect --format '{{.Name}} {{.Id}} {{.HostConfig.NetworkMode}}' left right fixed other moving\"")
        return {name:(ident, mode) for name, ident, mode in (row.split() for row in output.splitlines())}
    before = sample()
    assert before["moving"][1] == "container:" + before["left"][0]
    machine.succeed("/run/current-system/specialisation/moved/bin/switch-to-configuration test")
    machine.wait_for_unit("podman-moving.service")
    after = sample()
    assert after["moving"][1] == "container:" + after["right"][0]
    assert [n for n in before if before[n] != after[n]] == ["moving"], (before, after)
  '';
}
