# The owner container's ID is the group ID. Membership is declared once,
# independently of any ports the owner publishes for its tenants.
{ lib }:
let
  flag = owner: "--network=container:${owner}";
  networkOptions =
    args:
    builtins.filter (
      arg:
      lib.any (prefix: arg == prefix || lib.hasPrefix (prefix + "=") arg) [
        "--network"
        "--net"
      ]
    ) args;
in
{
  inherit flag;

  resolve =
    containers:
    let
      owners = lib.filterAttrs (_: c: c.namespaceKind != null) containers;
      groups = lib.mapAttrs (owner: c: {
        inherit owner;
        kind = c.namespaceKind;
        tenants = builtins.attrNames (lib.filterAttrs (_: t: t.join == owner) containers);
      }) owners;
      validate =
        name: c:
        let
          owner = c.join;
          flags = networkOptions c.extraOptions;
          rawJoin =
            arg:
            lib.any (prefix: lib.hasPrefix prefix arg) [
              "--network=container:"
              "--net=container:"
            ];
          check = assertion: message: {
            inherit assertion;
            message = "network group: ${name} ${message}";
          };
        in
        if owner == null then
          [
            (check (
              !lib.any rawJoin flags && !lib.any (lib.hasPrefix "container:") c.networks
            ) "must declare join instead of a raw group flag")
          ]
        else
          [
            (check (builtins.hasAttr owner owners) "joins undeclared owner ${owner}")
            (check (c.namespaceKind == null) "cannot own a group and join ${owner}")
            (check (
              flags == [ (flag owner) ] && c.networks == [ ]
            ) "needs exactly one network mode matching ${owner}")
            (check (c.ports == [ ]) "must publish ports through ${owner}")
            (check (builtins.elem owner c.dependsOn) "must depend on ${owner}")
          ];
    in
    {
      inherit groups;
      assertions = lib.concatLists (lib.mapAttrsToList validate containers);
    };
}
