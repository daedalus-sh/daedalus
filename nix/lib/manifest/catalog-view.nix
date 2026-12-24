# The catalog, as facts (wave 6.6.6): what can be installed on this box,
# what each entry needs, the setup the operator does by hand, and what
# stays when it is removed.
#
# An entry is an app (`kind = "app"`), a connector or a package (`form`).
# It is listed whether it is on or off, so the catalog and its setup steps
# are there before anything starts. Installing and removing are the module
# switch that already exists (modules.set_module_enabled): a draft, landed
# by Apply. Nothing here starts, stops or writes anything.
#
# - A need is met when its role has a provider that is on or is one the
#   platform does itself (`given`), or the module it names is on. `candidates`
#   are the modules that would meet it. A capability (a machine's offer) is
#   not known here: null.
# - A setup step is `provided` when the vault file it returns exists in the
#   module's own vault folder, `missing` when it does not, and `manual` when
#   the box cannot see it (its `verify` says how to check). Never a value.
# - A step's link is its own https URL, or a path on one of the module's own
#   services, which exists only while the module is on (null otherwise).
# - `retained` is what removal keeps (spec 2: uninstall retains persistent
#   resources by default): its state directories, databases and vault
#   slots. `impact` is what stops with it, predicted from provenance.
# - A package's `parts` are the member entries it switches together.
{ lib }:
{
  definitions,
  enabled,
  inventory ? { },
  webApps ? { },
  vaultHas ? _: _: false,
  given ? [ ],
}:
let
  listed =
    def:
    def.kind == "app"
    || builtins.elem (def.form or null) [
      "connector"
      "package"
    ];
  ids = lib.sort lib.lessThan (lib.attrNames (lib.filterAttrs (_: listed) definitions));
  candidates =
    role: lib.filter (id: (definitions.${id}.provides or { }) ? ${role}) (lib.attrNames definitions);
  need =
    key: n:
    let
      kind =
        if n ? role then
          "role"
        else if n ? module then
          "module"
        else
          "capability";
      target = n.${kind};
      able =
        if kind == "role" then
          candidates target
        else if kind == "module" then
          [ target ]
        else
          [ ];
      by = lib.findFirst enabled null able;
    in
    {
      need = key;
      inherit kind target by;
      candidates = able;
      missing = n.missing or "block";
      reason = n.reason or "";
      met =
        if kind == "capability" then null else by != null || kind == "role" && builtins.elem target given;
    };
  # The host of one of the module's own services, while it is on.
  hostOf =
    id: service:
    let
      name =
        if webApps ? ${service} then
          service
        else if service == "web" && webApps ? ${id} then
          id
        else
          null;
    in
    if name == null || !(enabled id) then null else webApps.${name}.hostname;
  step =
    id: s:
    let
      host = if s ? service then hostOf id s.service else null;
    in
    {
      inherit (s) id text;
      url = s.url or (if host != null then "https://${host}${s.path or "/"}" else null);
      values = s.values or { };
      slot = s.slot or null;
      verify = s.verify or null;
      state = if s ? slot then (if vaultHas id s.slot then "provided" else "missing") else "manual";
    };
  entry =
    id:
    let
      def = definitions.${id};
      inv = inventory.${id} or { };
      sorted = l: lib.sort lib.lessThan (lib.unique l);
    in
    {
      inherit (def) name icon kind;
      form = def.form or "app";
      enabled = enabled id;
      needs = lib.mapAttrsToList need (def.needs or { });
      setup = map (step id) (def.setup or [ ]);
      parts = def.parts or [ ];
      impact = {
        runs = sorted (lib.attrNames (inv.runs or { }));
        units = sorted (lib.filter (u: !lib.hasPrefix "podman-" u) (inv.unitContributions or [ ]));
      };
      retained = {
        state = sorted (inv.state or [ ]);
        databases = sorted (inv.databases or [ ]);
        slots = sorted (inv.secretSlots or [ ]);
      };
    };
in
{
  data.entries = lib.genAttrs ids entry;
}
