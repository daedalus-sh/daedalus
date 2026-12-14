# Translate managed data to ordinary definitions. Only declared options can
# receive values. site.json still owns higher-priority live switches.
{ lib }:
{ source, declarations }:
let
  inherit
    (import ./managed-json.nix { inherit lib; } {
      inherit source;
      file = "modules.json";
      fields = [ "modules" ];
    })
    fail
    keys
    object
    field
    ;
  entries = object "modules" (field "modules");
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
