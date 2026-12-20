# The pages each module fronts in the control plane's rail (`faces.pages`),
# as the fact table the controller resolves the rail from (6.6.1), and the
# bindings that must hold across modules before anything is exported:
#
# - a page `<category>/<key>` has exactly one owner, the module that places
#   it and names its probes;
# - a module that joins a page joins one that some definition owns;
# - an action a module names (`actions.<name>`) resolves to one fixed root
#   verb that the same module contributes, and that takes no parameter
#   (6.6.2): the declaration selects what the release already runs, never a
#   unit, a command or an argument of its own.
#
# A page whose view is `generic` carries its subject: what the module runs,
# publishes and contributes, read from option provenance (inventory.nix) on
# this host, never from a name. Its version, changelog, logs and health are
# read through those, so it needs no page code of its own.
#
# Which page is on, off or not offered is the controller's decision, made
# from this table and nothing else (agent/src/service/web/tabs.rs).
{ lib }:
{
  definitions,
  enabled,
  # Module id → { runs; services; unitContributions; } (inventory.nix).
  inventory ? { },
  # webApp name → { hostname; healthPath; }.
  webApps ? { },
  # Module id → setting name → its value on this host, or null.
  settingOf ? (_: _: null),
  # Verb name → { unit; timeoutSec; selectors; patterns; owners; }.
  verbs ? { },
}:
let
  declared = lib.concatLists (
    lib.mapAttrsToList (
      module: def:
      lib.mapAttrsToList (key: p: {
        inherit module;
        page = "${p.category}/${key}";
        join = p.join or false;
      }) (def.faces.pages or { })
    ) definitions
  );
  byPage = lib.groupBy (d: d.page) declared;
  owners = lib.mapAttrs (_: ds: map (d: d.module) (lib.filter (d: !d.join) ds)) byPage;
  pageErrors = lib.concatLists (
    lib.mapAttrsToList (
      page: os:
      lib.optional (os == [ ])
        "${page}: joined by ${
          lib.concatStringsSep ", " (map (d: d.module) byPage.${page})
        } but owned by no module"
      ++ lib.optional (lib.length os > 1) "${page}: owned by ${lib.concatStringsSep " and " os}"
    ) owners
  );

  # An action is checked where its module is on: a verb exists only there.
  actionErrors = lib.concatLists (
    lib.mapAttrsToList (
      id: def:
      lib.optionals (enabled id) (
        lib.concatLists (
          lib.mapAttrsToList (
            name: a:
            let
              at = "${id} action ${name}";
              v = verbs.${a.verb} or null;
            in
            if v == null then
              [ "${at}: ${a.verb} is not a root verb on this host" ]
            else
              lib.optional (v.owners != [ id ]) "${at}: ${a.verb} is not contributed by ${id} alone"
              ++ lib.optional (
                v.selectors != { } || v.patterns != { } || lib.hasInfix "{" v.unit
              ) "${at}: ${a.verb} takes parameters; an action names a fixed verb"
          ) (def.actions or { })
        )
      )
    ) definitions
  );

  empty = {
    runs = { };
    services = [ ];
    unitContributions = [ ];
  };
  # Only what a page shows: no environment, no path, no secret slot.
  plain =
    s: v:
    if
      builtins.elem s.type [
        "path"
        "reference"
      ]
    then
      null
    else
      v;
  subject =
    id: def:
    let
      inv = inventory.${id} or empty;
      services = lib.filter (n: webApps ? ${n}) inv.services;
    in
    {
      inherit (def) name icon;
      runs = lib.sort lib.lessThan (builtins.attrNames inv.runs);
      services = map (n: {
        name = n;
        # The one label under the base domain (traefik's rule), so the
        # page links the same host the rail does without naming the domain.
        host = lib.head (lib.splitString "." webApps.${n}.hostname);
        healthPath = webApps.${n}.healthPath or null;
      }) (lib.sort lib.lessThan services);
      units = lib.sort lib.lessThan (lib.filter (u: !lib.hasPrefix "podman-" u) inv.unitContributions);
      settings = lib.mapAttrs (n: s: {
        inherit (s) label type;
        value = plain s (settingOf id n);
      }) (def.settings or { });
      # The generic page lists each step's words; the catalog shows the rest.
      setup = map (s: s.text) (def.setup or [ ]);
    };
  page =
    id: def: key: p:
    if (p.view or null) == "generic" then
      let
        s = subject id def;
      in
      p
      // {
        probes = p.probes or (map (x: x.name) s.services);
        subject = s;
      }
    else if p ? label then
      # Drawn by its module: the rail labels it with the declared name and
      # the module's own mark, a file under the UI's public/.
      p // { logo = def.icon; }
    else
      p;
  actions =
    def:
    lib.mapAttrs (
      _: a:
      a
      // {
        inherit (verbs.${a.verb}) unit timeoutSec;
      }
    ) (def.actions or { });
  shown = def: (def.faces.pages or { }) != { } || (def.actions or { }) != { };
in
{
  errors = pageErrors ++ actionErrors;
  # The glue units a generic page shows, for the log viewer to list: the
  # page hides nothing the module runs (selection.nix hands them on).
  viewerUnits = lib.unique (
    lib.concatMap (
      id:
      let
        def = definitions.${id};
        generic = lib.any (p: (p.view or null) == "generic") (lib.attrValues (def.faces.pages or { }));
      in
      lib.optionals (enabled id && generic) (subject id def).units
    ) (lib.attrNames definitions)
  );
  data = {
    modules = lib.mapAttrs (
      id: def:
      {
        inherit (def) kind;
        enabled = enabled id;
        pages = lib.mapAttrs (page id def) (def.faces.pages or { });
      }
      // lib.optionalAttrs (enabled id && (def.actions or { }) != { }) {
        actions = actions def;
      }
    ) (lib.filterAttrs (_: shown) definitions);
  };
}
