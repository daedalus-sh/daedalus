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
      !valid
      || !builtins.elem proto [
        "tcp"
        "udp"
      ]
      || !lib.types.port.check port
      || port == 0
    then
      throw "fence: expected an IPv4 peer, TCP or UDP and a port"
    else
      "ip ${direction} ${address} ${proto} dport ${toString port} accept";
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
  mkOwner =
    {
      name,
      policy,
      tenants,
    }:
    let
      rendered = compile policy;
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
          inside -f ${rules}
          inside -j list table inet daedalus_fence | jq -e '
            ([.nftables[].chain? | select(.policy == "drop") | .hook] | sort) == ["forward","input","output"]
            and ([.nftables[].rule? | select(. != null)] | length) == ${toString rendered.count}
          ' >/dev/null
          [[ $(identity) == "$before" ]]
        '';
      };
      # BindsTo queues stops on owner loss. Podman cannot replace the old
      # owner until its last dependant has completed ExecStopPost.
      drain = pkgs.writeShellApplication {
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
      container = {
        image = "localhost/daedalus-netns:${image.imageTag}";
        imageStream = image;
        extraOptions = [
          "--cap-drop=ALL"
          "--read-only"
        ];
      };
      # OCI defaults accept status 1 during cleanup. On this owner, a
      # failed ExecStartPost must fail the entire start transaction.
      ownerService.serviceConfig.SuccessExitStatus = lib.mkForce "";
      ownerService.serviceConfig.ExecStartPre = lib.mkBefore [ (lib.getExe drain) ];
      ownerService.serviceConfig.ExecStartPost = [ (lib.getExe load) ];
      tenantService = {
        after = [ unit ];
        # Requeue the tenant on automatic recovery as well as an explicit
        # restart. BindsTo alone stops it when the owner disappears.
        wantedBy = [ unit ];
        bindsTo = [ unit ];
        partOf = [ unit ];
      };
      inherit load rules;
    };
in
{
  inherit privateRanges compile mkOwner;
}
