# Pure reservation ledger. A caller persists accepted additions in Git.
# Keep retired entries in conflict checks, including disabled workloads.
{ lib }:
let
  fail = id: why: throw "site/network.json allocations.${id}: ${why}";
  validId = id: builtins.isString id && builtins.match "[a-zA-Z0-9][a-zA-Z0-9._-]*" id != null;
  bits =
    width: n:
    let
      digits = lib.toBaseDigits 2 n;
    in
    lib.concatStrings (lib.replicate (width - lib.length digits) "0")
    + lib.concatMapStrings toString digits;
  ip =
    id: addr:
    let
      octets = lib.splitString "." addr;
      hextets = lib.splitString ":" (lib.network.ipv6.fromString addr).address;
      decimal = x: builtins.match "0|[1-9][0-9]{0,2}" x != null && lib.toInt x <= 255;
    in
    if !builtins.isString addr then
      fail id "expected address"
    else if lib.length octets == 4 && lib.all decimal octets then
      lib.concatMapStrings (x: bits 8 (lib.toInt x)) octets
    else if builtins.match "[0-9A-Fa-f:]*:[0-9A-Fa-f:]+" addr != null && lib.length hextets == 8 then
      lib.concatMapStrings (x: bits 16 (lib.fromHexString x)) hextets
    else
      fail id "invalid IP address";

  parse =
    id: row:
    let
      node = row.node or "controller";
      namespace = row.namespace or "host";
      retired = row.retired or false;
      port = row.port or null;
      protocol = row.protocol or "tcp";
      isPort = row ? port;
      isSubnet = row ? subnet;
      kind =
        if isPort then
          "port"
        else if isSubnet then
          "subnet"
        else
          "peer";
      allowed = [
        "node"
        "namespace"
        "retired"
      ]
      ++ (
        if isPort then
          [
            "port"
            "protocol"
            "address"
          ]
        else if isSubnet then
          [ "subnet" ]
        else
          [
            "address"
            "bridge"
          ]
      );
      parts = lib.splitString "/" row.subnet;
      address =
        if isSubnet then
          lib.head parts
        else
          row.address or (if isPort then "0.0.0.0" else fail id "missing address");
      binary = ip id address;
      family = builtins.stringLength binary;
      width = if isSubnet then lib.toInt (lib.last parts) else family;
      prefix = builtins.substring 0 width binary;
      suffix = builtins.substring width family binary;
    in
    if
      !validId id
      || !builtins.isAttrs row
      || !validId node
      || !validId namespace
      || !builtins.isBool retired
      || removeAttrs row allowed != { }
    then
      fail id "invalid fields or scope"
    else if
      isPort
      && (
        !(builtins.isInt port)
        || port < 1
        || port > 65535
        || !(builtins.elem protocol [
          "tcp"
          "udp"
        ])
      )
    then
      fail id "invalid port or protocol"
    else if
      isSubnet && (lib.length parts != 2 || width < 0 || width > family || lib.hasInfix "1" suffix)
    then
      fail id "expected aligned subnet"
    else if kind == "peer" && !(validId (row.bridge or null)) then
      fail id "expected bridge ID"
    else
      {
        inherit
          id
          row
          node
          namespace
          kind
          retired
          protocol
          port
          prefix
          family
          ;
      };

  sameScope = a: b: a.node == b.node && a.namespace == b.namespace && a.family == b.family;
  wildcard = a: !lib.hasInfix "1" a.prefix;
  overlaps =
    a: b:
    sameScope a b
    && a.kind == b.kind
    && (
      if a.kind == "port" then
        a.protocol == b.protocol && a.port == b.port && (wildcard a || wildcard b || a.prefix == b.prefix)
      else
        lib.hasPrefix a.prefix b.prefix || lib.hasPrefix b.prefix a.prefix
    );
  checkPeer =
    rows: a:
    let
      b = rows.${a.row.bridge} or (fail a.id "unknown bridge ${a.row.bridge}");
      rest = lib.removePrefix b.prefix a.prefix;
    in
    if
      b.kind != "subnet"
      || !sameScope a b
      || (!a.retired && b.retired)
      || !(lib.hasPrefix b.prefix a.prefix)
      || builtins.match "0*1?" rest != null
      || (a.family == 32 && !(lib.hasInfix "0" rest))
    then
      fail a.id "invalid peer or reserved address on ${b.id}"
    else
      true;
  validate =
    ledger:
    let
      rows = lib.mapAttrs parse ledger;
      check =
        a:
        let
          other = lib.findFirst (b: a.id < b.id && overlaps a b) null (lib.attrValues rows);
        in
        if other != null then
          fail a.id "conflicts with ${other.id}"
        else if a.kind == "peer" then
          checkPeer rows a
        else
          true;
    in
    builtins.deepSeq rows (builtins.seq (lib.all check (lib.attrValues rows)) rows);

  # Ordered candidate list supplied by policy. Invalid ranges fail instead
  # of looking exhausted. Existing IDs survive a change of preference.
  propose =
    ledger: id: candidates:
    let
      rows = validate ledger;
      free =
        row:
        let
          candidate = parse id row;
        in
        builtins.deepSeq candidate (!(lib.any (overlaps candidate) (lib.attrValues rows)));
      selected = lib.findFirst free (fail id "range exhausted") candidates;
    in
    if rows ? ${id} then
      if rows.${id}.retired then fail id "retired reservation" else ledger
    else
      transition ledger ledger (ledger // { ${id} = selected; });

  # Compare both the preview base and all old assignments. Retirement is
  # one-way. The eventual Site writer must serialize this with its commit.
  transition =
    base: current: next:
    if base != current then
      throw "network allocation preview is stale"
    else if
      lib.all (
        id:
        let
          old = current.${id};
          new = next.${id} or null;
        in
        new == old || new == old // { retired = true; } || fail id "cannot remove or renumber"
      ) (lib.attrNames current)
    then
      builtins.seq (validate next) next
    else
      throw "invalid allocation transition";

  read =
    source:
    let
      doc = import ./managed-json.nix { inherit lib; } {
        inherit source;
        file = "network.json";
        fields = [
          "allocations"
          "exits"
          "overrides"
        ];
      };
      ledger = doc.object "allocations" (doc.field "allocations");
      rows = validate ledger;
      # An ID nobody reserved takes the catalog's own value, if that is free
      # beside the reservations: a new site reserves nothing.
      catalog =
        id: why: row: field:
        if rows ? ${id} || row.${field} == null then
          fail id why
        else
          (propose ledger id [ row ]).${id}.${field};
      date =
        value:
        let
          parts =
            if builtins.isString value then
              builtins.match "([1-9][0-9]{3})-(0[1-9]|1[0-2])-(0[1-9]|[12][0-9]|3[01])" value
            else
              null;
          year = lib.toInt (builtins.head parts);
          month = builtins.elemAt parts 1;
          day = builtins.elemAt parts 2;
          leap = lib.mod year 4 == 0 && (lib.mod year 100 != 0 || lib.mod year 400 == 0);
          last =
            if month == "02" then
              (if leap then "29" else "28")
            else if
              builtins.elem month [
                "04"
                "06"
                "09"
                "11"
              ]
            then
              "30"
            else
              "31";
        in
        parts != null && day <= last;
      exits = lib.mapAttrs (
        name: raw:
        let
          path = "exits.${name}";
          row = doc.keys path [ "vault" "keyExpiry" "reminderDates" ] raw;
          slug = x: builtins.isString x && builtins.match "[a-z][a-z0-9-]{0,52}" x != null;
        in
        if !slug name || !slug (row.vault or null) || lib.hasSuffix "-exporter" name then
          doc.fail path "expected an owner and vault module ID"
        else if
          !(
            date (row.keyExpiry or null)
            && builtins.isList (row.reminderDates or null)
            && row.reminderDates != [ ]
            && lib.all (d: date d && d < row.keyExpiry) row.reminderDates
          )
        then
          doc.fail path "expected expiry and earlier reminder dates"
        else
          row
      ) (doc.object "exits" (doc.field "exits"));
      vaults = map (row: row.vault) (lib.attrValues exits);
      select =
        kind: field:
        lib.mapAttrs (_: r: r.row.${field}) (
          lib.filterAttrs (
            _: r: !r.retired && r.node == "controller" && r.namespace == "host" && r.kind == kind
          ) rows
        );
    in
    if lib.length (lib.unique vaults) != lib.length vaults then
      doc.fail "exits" "each exit requires its own vault module"
    else
      builtins.deepSeq exits (
        builtins.seq rows rec {
          inherit exits;
          overrides = doc.object "overrides" (doc.field "overrides");
          subnets = select "subnet" "subnet";
          peer =
            bridge: id:
            let
              key = "${bridge}.${id}";
              value = rows.${key} or (fail key "missing peer");
            in
            if value.row.bridge or null != bridge then
              fail key "incorrect bridge"
            else
              (select "peer" "address").${key} or (fail key "inactive peer");
          gateway24 =
            id:
            let
              cidr = subnets.${id};
            in
            if lib.hasSuffix ".0/24" cidr then
              lib.removeSuffix "0/24" cidr + "1"
            else
              fail id "this gateway requires an IPv4 /24";
          tcp = id: hostPort id "tcp" null;
          hostPort =
            id: protocol: default:
            let
              binding =
                bindings.${id} or {
                  inherit protocol;
                  address = "0.0.0.0";
                  port = catalog id "missing active host port" {
                    inherit protocol;
                    port = default;
                  } "port";
                };
            in
            if binding.protocol != protocol || binding.address != "0.0.0.0" then
              fail id "wrong listener or protocol"
            else
              binding.port;
          subnet =
            id: default: subnets.${id} or (catalog id "missing active subnet" { subnet = default; } "subnet");
          bindings =
            lib.mapAttrs
              (_: r: {
                inherit (r) port protocol;
                address = r.row.address or "0.0.0.0";
              })
              (
                lib.filterAttrs (
                  _: r: !r.retired && r.node == "controller" && r.namespace == "host" && r.kind == "port"
                ) rows
              );
        }
      );
in
{
  inherit
    read
    validate
    transition
    propose
    ;
}
