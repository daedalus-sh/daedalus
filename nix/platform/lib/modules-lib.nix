# Translate managed data to ordinary definitions. Only declared options can
# receive values. site.json still owns higher-priority live switches.
{ lib }:
{ source, declarations }:
let
  fail = path: why: throw "site/modules.json ${path}: ${why}";
  object = path: value: if builtins.isAttrs value then value else fail path "expected an object";
  keys =
    path: allowed: value:
    let
      extra = builtins.attrNames (removeAttrs (object path value) allowed);
    in
    if extra == [ ] then value else fail "${path}.${builtins.head extra}" "unknown field";

  # fromJSON silently keeps the last duplicate. Count object separators
  # outside strings and compare with the decoded tree, including nested maps.
  separators = builtins.split ''"([^"\\]|\\.)*"|(:)'' source;
  countKeys =
    v:
    if builtins.isAttrs v then
      lib.length (builtins.attrNames v) + countKeys (builtins.attrValues v)
    else if builtins.isList v then
      lib.foldl' (n: x: n + countKeys x) 0 v
    else
      0;
  doc = keys "root" [ "managedBy" "version" "modules" ] (
    builtins.addErrorContext "reading site/modules.json" (builtins.fromJSON source)
  );
  entries =
    if lib.count (m: builtins.isList m && builtins.elem ":" m) separators != countKeys doc then
      fail "root" "duplicate object key"
    else if doc.managedBy or null != "daedalus" then
      fail "managedBy" "expected daedalus"
    else if !(builtins.isInt (doc.version or null)) || doc.version != 1 then
      fail "version" "expected 1"
    else
      object "modules" (doc.modules or null);

  # Nix treats _type in a definition as a module-system directive.
  plain =
    path: value:
    if builtins.isAttrs value then
      if value ? _type then
        fail "${path}._type" "reserved field"
      else
        lib.mapAttrs (k: plain "${path}.${k}") value
    else if builtins.isList value then
      map (plain path) value
    else
      value;
  settingsFor =
    path: opts:
    lib.mapAttrs (
      key: value:
      let
        p = "${path}.${key}";
        opt = opts.${key} or null;
      in
      if key == "enable" || key == "_type" || lib.hasSuffix "SopsFile" key then
        fail p "reserved setting"
      else if opt == null then
        fail p "unknown setting"
      else if lib.isOption opt then
        plain p value
      else
        settingsFor p opt (object p value)
    );

  read =
    id: raw:
    let
      path = "modules.${id}";
      entry = keys path [ "enabled" "settings" "parts" ] raw;
      opts = declarations.${id} or { };
      settings = object "${path}.settings" (entry.settings or { });
      parts = lib.mapAttrs (
        part: on: if builtins.isBool on then on else fail "${path}.parts.${part}" "expected a boolean"
      ) (object "${path}.parts" (entry.parts or { }));
      checked = settingsFor "${path}.settings" opts settings;
      switches = lib.mapAttrs (
        part: on:
        let
          p = "${path}.parts.${part}";
        in
        if !(lib.isOption (opts.${part}.enable or null)) then fail p "unknown part" else { enable = on; }
      ) parts;
    in
    if id == "" || id == "_type" then
      fail path "invalid module id"
    else if !builtins.isBool (entry.enabled or null) then
      fail "${path}.enabled" "expected a boolean"
    else if !(lib.isOption (opts.enable or null)) then
      if entry.enabled then
        fail path "unknown module"
      else
        builtins.seq settings (builtins.deepSeq parts null)
    else
      # Validate before merging so even a shadowed settings.enable is rejected.
      builtins.deepSeq checked (
        builtins.deepSeq switches (lib.recursiveUpdate checked switches // { enable = entry.enabled; })
      );
  parsed = lib.mapAttrs read entries;
in
{
  modules = lib.filterAttrs (_: v: v != null) parsed;
  warnings = lib.mapAttrsToList (
    id: _: "site/modules.json modules.${id}: disabled module is unavailable"
  ) (lib.filterAttrs (_: v: v == null) parsed);
}
