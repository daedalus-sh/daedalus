# site/dispatch.json — who serves each migrating operation while Phase 6
# moves them from the app to Rust (temporary, until 6.10.1): operation id →
# "node", "both" or "rust". This reads the document and checks its form
# (header, field, values, duplicates, sorted keys); what each id may be set
# to is the control plane's check (stacks/daedalus/dispatch.nix), which
# knows the handlers and the inputs.
{ lib }:
source:
let
  inherit
    (import ./managed-json.nix { inherit lib; } {
      inherit source;
      file = "dispatch.json";
      fields = [ "operations" ];
    })
    fail
    object
    field
    ;
  operations = object "operations" (field "operations");
  values = [
    "node"
    "both"
    "rust"
  ];
  idPattern = "[a-z][a-z0-9_-]*([.][a-z][a-z0-9_-]*)*";
  checked = lib.mapAttrs (
    id: value:
    let
      path = "operations.${id}";
    in
    if builtins.match idPattern id == null then
      fail path "invalid operation id"
    else if !(builtins.elem value values) then
      fail path "expected one of node, both, rust"
    else
      value
  ) operations;
  # The keys as written, in order: a writer keeps them sorted, so a diff is
  # one line per change.
  written = lib.filter builtins.isList (builtins.split ''"([^"\\]*)":'' source);
  order = builtins.filter (k: k != "managedBy" && k != "version" && k != "operations") (
    map builtins.head written
  );
in
if !(lib.hasPrefix ''{"managedBy":"daedalus","version":1,'' source) then
  fail "root" ''the first line must be {"managedBy":"daedalus","version":1,''
else if !(lib.hasSuffix "\n" source) then
  fail "root" "missing final newline"
else if order != lib.sort lib.lessThan order then
  fail "operations" "keys must be sorted"
else
  checked
