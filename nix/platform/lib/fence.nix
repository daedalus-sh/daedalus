# One policy per shared network namespace. Only the idle owner starts
# before policy installation. Tenants require its completed start job.
{ pkgs }:
let
  inherit (pkgs) lib;
  privateRanges = [
    "0.0.0.0/8"
    "10.0.0.0/8"
    "100.64.0.0/10"
    "127.0.0.0/8"
    "169.254.0.0/16"
    "172.16.0.0/12"
    "192.0.0.0/24"
    "192.168.0.0/16"
    "198.18.0.0/15"
    "224.0.0.0/4"
    "240.0.0.0/4"
  ];
  uidText =
    uid:
    if builtins.isInt uid && uid >= 0 && uid < 65536 then
      toString uid
    else
      throw "fence: expected a mapped container UID";
  # A bridge whose range Podman allocates has no stable address at
  # evaluation time. Bind numeric values when the owner starts.
  bridgeVar =
    address:
    let
      inherit (address) bridge field;
    in
    if
      builtins.match "[a-z][a-z0-9-]*" bridge == null
      || !(builtins.elem field [
        "subnet"
        "gateway"
      ])
      ||
        removeAttrs address [
          "bridge"
          "field"
        ] != { }
    then
      throw "fence: invalid dynamic bridge reference"
    else
      "scope_${lib.replaceStrings [ "-" ] [ "_" ] bridge}_${field}";
  defineBridge =
    address:
    let
      variable = bridgeVar address;
      pattern = if address.field == "subnet" then "^[0-9.]+/[0-9]+$" else "^[0-9.]+$";
    in
    ''
      value=$(podman network inspect ${lib.escapeShellArg address.bridge} | jq -er '
        [.[0].subnets[] | select(.subnet | contains(":") | not)] |
        if length == 1 then .[0].${address.field} else error("expected one IPv4 subnet") end |
        select(test("${pattern}"))
      ')
      definitions+=(-D "${variable}=$value")
    '';
  peerRule =
    direction:
    {
      address,
      port,
      proto ? "tcp",
    }:
    let
      octets = lib.splitString "." address;
      valid =
        lib.length octets == 4
        && lib.all (x: builtins.match "0|[1-9][0-9]{0,2}" x != null && lib.toInt x < 256) octets;
    in
    if
      (!builtins.isAttrs address && !valid)
      || !builtins.elem proto [
        "tcp"
        "udp"
      ]
      || !lib.types.port.check port
      || port == 0
    then
      throw "fence: expected an IPv4 peer, TCP or UDP and a port"
    else
      "ip ${direction} ${
        if builtins.isAttrs address then "$" + bridgeVar address else address
      } ${proto} dport ${toString port} accept";
  outbound =
    {
      uid,
      peers ? [ ],
      internet ? false,
    }:
    let
      who = "meta skuid ${uidText uid}";
    in
    map (p: "${who} ${peerRule "daddr" p}") peers
    ++ lib.optional internet "${who} meta nfproto ipv4 jump outside";
  compile =
    {
      inbound ? [ ],
      members,
    }:
    let
      users = map (m: uidText m.uid) members;
      incoming = map (peerRule "saddr") inbound;
      outgoing = lib.concatMap outbound members;
      common = [ "ct state established,related accept" ];
      input = [ "iifname lo accept" ] ++ common ++ incoming;
      output = [ "oifname lo accept" ] ++ common ++ outgoing ++ [ "reject" ];
      outside = map (range: "ip daddr ${range} reject") privateRanges ++ [ "accept" ];
      chain =
        name: rules:
        "chain ${name} {\n"
        + lib.optionalString (name != "outside") "type filter hook ${name} priority filter; policy drop;\n"
        + lib.concatMapStrings (rule: "${rule}\n") rules
        + "}\n";
    in
    builtins.deepSeq users (
      if lib.length users != lib.length (lib.unique users) then
        throw "fence: conflicting members share a UID"
      else
        {
          count = lib.length (input ++ output ++ outside);
          # One nft transaction covers both families. Reruns replace only our
          # own table. Unlisted IPv6 connections remain closed.
          text = ''
            add table inet daedalus_fence
            flush table inet daedalus_fence
            table inet daedalus_fence {
            ${chain "outside" outside}
            ${chain "input" input}
            ${chain "forward" [ ]}
            ${chain "output" output}
            }
          '';
        }
    );
  lifecycle =
    {
      name,
      tenants,
      runtimeDrain ? false,
      load,
    }:
    let
      # BindsTo queues stops on owner loss. Podman cannot replace the old
      # owner until its last dependant has completed ExecStopPost.
      drain =
        if runtimeDrain then
          import ./drain-owner.nix { inherit pkgs name; }
        else
          pkgs.writeShellApplication {
            name = "wait-for-namespace-tenants";
            runtimeInputs = [
              pkgs.podman
              pkgs.coreutils
            ];
            text = ''
              deadline=$((SECONDS + 120))
              set -- ${lib.escapeShellArgs tenants}
              for tenant do
                while podman container exists "$tenant"; do
                  if (( SECONDS >= deadline )); then
                    echo "Timed out waiting for $tenant to leave the old namespace" >&2
                    exit 2
                  fi
                  sleep 1
                done
              done
            '';
          };
      unit = "podman-${name}.service";
    in
    {
      # OCI defaults accept status 1 during cleanup. On this owner, a
      # failed ExecStartPost must fail the entire start transaction.
      ownerService.serviceConfig.SuccessExitStatus = lib.mkForce "";
      ownerService.serviceConfig.ExecStartPre = lib.mkBefore [ (lib.getExe drain) ];
      ownerService.serviceConfig.ExecStartPost = [ (lib.getExe load) ];
      # The policy of THIS generation, held on a live owner. A switch that
      # stops the owner can see it pulled up again (a tenant's deploy, a
      # timer) before its daemon-reload, under the old unit: its
      # ExecStartPost then loads the old policy, and the switch's later
      # start of an active owner is a no-op. This unit loads the same
      # policy again, idempotently; `stopIfChanged = false` makes a switch
      # RESTART it after the reload when the policy changed, even if
      # something started it in between, so the new rules always land.
      fenceService = {
        description = "Hold ${name}'s namespace policy to this generation's";
        after = [ unit ];
        bindsTo = [ unit ];
        partOf = [ unit ];
        wantedBy = [ unit ];
        stopIfChanged = false;
        serviceConfig = {
          Type = "oneshot";
          RemainAfterExit = true;
          ExecStart = lib.getExe load;
        };
      };
      tenantService = {
        after = [ unit ];
        # Requeue the tenant on automatic recovery as well as an explicit
        # restart. BindsTo alone stops it when the owner disappears.
        wantedBy = [ unit ];
        bindsTo = [ unit ];
        partOf = [ unit ];
      };
    };
  mkOwner =
    {
      name,
      policy,
      tenants,
    }:
    let
      rendered = compile policy;
      bridges = lib.unique (
        lib.filter builtins.isAttrs (
          map (p: p.address) (lib.concatMap (m: m.peers or [ ]) policy.members ++ (policy.inbound or [ ]))
        )
      );
      definitions = lib.optionalString (bridges != [ ]) ''
        definitions=()
        ${lib.concatMapStrings defineBridge bridges}
      '';
      args = lib.optionalString (bridges != [ ]) "\"\${definitions[@]}\" ";
      rules = pkgs.writeText "namespace-policy.nft" rendered.text;
      image = pkgs.dockerTools.streamLayeredImage {
        name = "localhost/daedalus-netns";
        config = {
          Entrypoint = [
            (lib.getExe pkgs.catatonit)
            "-P"
          ];
          User = "65534:65534";
        };
      };
      load = pkgs.writeShellApplication {
        name = "install-namespace-policy";
        runtimeInputs = [
          pkgs.podman
          pkgs.util-linux
          pkgs.nftables
          pkgs.jq
          pkgs.coreutils
        ];
        text = ''
          owner=${lib.escapeShellArg name}
          identity() { podman inspect --format '{{.Id}} {{.State.Running}} {{.NetworkSettings.SandboxKey}}' "$owner"; }
          before=$(identity)
          read -r id running key <<< "$before"
          [[ -n "$id" && "$running" == true && -n "$key" && -e "$key" ]]
          [[ ! "$key" -ef /proc/self/ns/net ]]
          inside() { podman unshare nsenter --net="$key" nft "$@"; }
          ${definitions}inside ${args}-f ${rules}
          inside -j list table inet daedalus_fence | jq -e '
            ([.nftables[].chain? | select(.policy == "drop") | .hook] | sort) == ["forward","input","output"]
            and ([.nftables[].rule? | select(. != null)] | length) == ${toString rendered.count}
          ' >/dev/null
          [[ $(identity) == "$before" ]]
        '';
      };
    in
    {
      container = {
        image = "localhost/daedalus-netns:${image.imageTag}";
        imageStream = image;
        extraOptions = [
          "--cap-drop=ALL"
          "--read-only"
        ];
      };
      inherit load rules;
    }
    // lifecycle { inherit name tenants load; };
in
{
  inherit
    privateRanges
    compile
    mkOwner
    peerRule
    lifecycle
    ;
}
