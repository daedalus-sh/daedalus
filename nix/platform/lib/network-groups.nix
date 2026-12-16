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
          else if variant == "offline" then
            [ "--network=none" ]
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
          && (!(host c || variant == "offline") || c.ports == [ ]);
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
    ++ lib.concatLists (
      lib.mapAttrsToList (
        id: v:
        let
          ports = containers.${v.container}.ports or [ ];
          private = v.controlPort == null;
          # On private exits allow only explicit one-to-one host:listener
          # compatibility bindings. Reject ranges and implicit dynamic ports.
          parse = p: builtins.match "([1-9][0-9]{0,4}):([1-9][0-9]{0,4})(/tcp)?" p;
          bindings = map parse ports;
          listeners = (v.proxyPorts or [ ]) ++ [
            8000
            8001
          ];
        in
        [
          {
            assertion = builtins.elem v.exporter (groups.${v.container}.tenants or [ ]);
            message = "VPN exit ${id}: exporter ${v.exporter} must belong to ${v.container}";
          }
          {
            assertion =
              if private then
                (v.bridged or false)
                && lib.all (
                  pair:
                  pair != null
                  && lib.toInt (builtins.head pair) <= 65535
                  && lib.toInt (builtins.elemAt pair 1) <= 65535
                  && !builtins.elem (builtins.elemAt pair 1) [
                    "8000"
                    "8001"
                  ]
                ) bindings
              else
                builtins.elem "${toString v.controlPort}:8000" ports;
            message = "VPN exit ${id}: control transport and owner publications disagree";
          }
          {
            assertion = lib.length listeners == lib.length (lib.unique listeners);
            message = "VPN exit ${id}: repeated proxy listener or conflict with control or metrics";
          }
        ]
      ) exits
    );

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
