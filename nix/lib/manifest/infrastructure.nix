# Settings › Infrastructure and Settings › Accounts, as facts (wave 6.6.4).
#
# A role is a job with a fixed interface (`provides` in module.json); its
# provider is the module that is on and offers it. A module's dependents are
# the modules whose `needs` name it, directly or through a role it provides:
# what a switch takes with it, said before the switch is added to the draft.
# `required` is true while a dependent that is on blocks without it; such a
# role has no switch on the screen. The impact is the provider's own runs and
# units, which stop with it: a prediction, shown apart from what an Apply
# actually restarted.
#
# Only jobs done for the whole server are listed. One that apps do for each
# other (`films`), or the platform itself (`given`), has nothing to choose.
#
# An account is a credential in the vault with the modules that use it
# (`fleet.accounts`); never its value, which no export carries.
{ lib }:
{
  definitions,
  enabled,
  inventory ? { },
  accounts ? { },
  given ? [ ],
}:
let
  ids = lib.sort lib.lessThan (lib.attrNames definitions);
  needsOf = id: definitions.${id}.needs or { };
  providesOf = id: definitions.${id}.provides or { };
  between =
    r:
    let
      able = lib.filter (id: (providesOf id) ? ${r}) ids;
    in
    able != [ ] && lib.all (id: (definitions.${id}.kind or null) == "app") able;
  roleNames = lib.filter (r: !builtins.elem r given && !between r) (
    lib.unique (
      lib.sort lib.lessThan (
        lib.concatMap (id: lib.attrNames (providesOf id)) ids
        ++ lib.concatMap (
          id: lib.concatMap (n: lib.optional (n ? role) n.role) (lib.attrValues (needsOf id))
        ) ids
      )
    )
  );
  # Every need, flattened, with the module that has it.
  needs = lib.concatMap (
    id:
    lib.mapAttrsToList (key: n: {
      module = id;
      need = key;
      enabled = enabled id;
      missing = n.missing or "block";
      reason = n.reason or "";
      target =
        if n ? role then
          { inherit (n) role; }
        else if n ? module then
          { inherit (n) module; }
        else
          { };
    }) (needsOf id)
  ) ids;
  shown =
    n:
    {
      inherit (n)
        module
        need
        enabled
        missing
        reason
        ;
    }
    // lib.optionalAttrs (n.target ? role) { via = n.target.role; };
  blocking = list: lib.any (n: n.enabled && n.missing == "block") list;
  consumersOf = role: lib.filter (n: (n.target.role or null) == role) needs;
  dependentsOf =
    id:
    lib.filter (
      n: n.module != id && ((n.target.module or null) == id || (providesOf id) ? ${n.target.role or ""})
    ) needs;
  impact =
    id:
    let
      inv = inventory.${id} or { };
    in
    {
      runs = lib.sort lib.lessThan (lib.attrNames (inv.runs or { }));
      units = lib.sort lib.lessThan (
        lib.filter (u: !lib.hasPrefix "podman-" u) (inv.unitContributions or [ ])
      );
    };
  role =
    r:
    let
      candidates = lib.filter (id: (providesOf id) ? ${r}) ids;
      on = lib.filter enabled candidates;
      consumers = consumersOf r;
    in
    {
      inherit candidates;
      provider = if on == [ ] then null else lib.head on;
      required = blocking consumers;
      consumers = map shown consumers;
    };
  providers = lib.filter (id: providesOf id != { } || dependentsOf id != [ ]) ids;
in
{
  data = {
    roles = lib.genAttrs roleNames role;
    modules = lib.genAttrs providers (
      id:
      let
        d = dependentsOf id;
      in
      {
        name = definitions.${id}.name or id;
        enabled = enabled id;
        provides = lib.sort lib.lessThan (lib.attrNames (providesOf id));
        required = blocking d;
        dependents = map shown d;
        impact = impact id;
      }
    );
    accounts = lib.mapAttrs (_: a: {
      inherit (a) label settings;
      users = lib.sort lib.lessThan (lib.unique a.users);
    }) accounts;
  };
}
