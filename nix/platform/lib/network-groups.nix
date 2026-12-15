# The owner container's ID is the group ID. Membership is declared once,
# independently of any ports the owner publishes for its tenants.
{ lib }:
let
  inherit (import ./fleet-lib.nix { inherit lib; }) networkFlag;
  host =
    c:
    builtins.elem (c.networkVariant or "ordinary") [
      "hostDiscovery"
      "hostMetrics"
    ];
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
  inherit flag host;
  # Check the merged options too. Another module can append arguments
  # after mkRootlessContainer has decorated the original declaration.
  validateModes =
    memberships: containers:
    lib.mapAttrsToList (
      id: c:
      let
        attachments = memberships.${id} or [ ];
        variant = c.networkVariant or "ordinary";
        expected =
          if host c then
            [ "--network=host" ]
          else if c.join != null then
            [ (flag c.join) ]
          else
            map networkFlag attachments;
      in
      {
        assertion =
          c.networks == [ ]
          && networkOptions c.extraOptions == expected
          && (variant == "ordinary" || (c.join == null && c.namespaceKind == null && attachments == [ ]))
          && (c.join == null || attachments == [ ])
          && (!host c || c.ports == [ ]);
        message = "network run ${id}: mode ${variant} conflicts with namespace, attachments or publications. Declare networkRuns, join or networkVariant instead of raw network flags.";
      }
    ) containers;

  # Resolve by stable owner ID, never by a published port. Keep owner
  # publications separate from the tenant's selected outbound path.
  attach =
    groups: containers: id: record:
    let
      c = containers.${id};
      owner = if c.join == null then id else c.join;
      group = groups.${owner} or null;
    in
    record
    // {
      namespace =
        if host c then
          { kind = "host"; }
        else if c.join == null then
          { kind = "own"; }
        else
          {
            kind = "group";
            inherit owner;
          };
      variant = c.networkVariant or "ordinary";
      owns = groups.${id} or null;
      outbound =
        if group != null && group.kind == "vpn" then
          {
            kind = "exit";
            exit = owner;
          }
        else
          null; # No direct-access inference from bridge membership.
      publishedPorts = c.ports;
    };

  validateExits =
    groups: containers: exits:
    let
      owners = builtins.attrNames (lib.filterAttrs (_: g: g.kind == "vpn") groups);
      registered = lib.sort builtins.lessThan (map (v: v.container) (lib.attrValues exits));
    in
    [
      {
        assertion = owners == registered;
        message = "VPN owner IDs [${toString owners}] must match the exit registry [${toString registered}] exactly";
      }
    ]
    ++ lib.mapAttrsToList (id: v: {
      assertion =
        builtins.elem v.exporter (groups.${v.container}.tenants or [ ])
        && builtins.elem "${toString v.controlPort}:8000" (containers.${v.container}.ports or [ ]);
      message = "VPN exit ${id}: exporter ${v.exporter} and control port must belong to ${v.container}";
    }) exits;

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
