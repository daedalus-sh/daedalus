# Compare declared intent with the independent option provenance inventory.
# No file contents, host locations or secret values leave this evaluation.
{ lib }:
{ config, options, ... }@host:
let
  inherit (config) fleet;
  inv = (import ./inventory.nix { inherit lib; } host).modules;
  names = builtins.attrNames;
  same = a: b: lib.sort builtins.lessThan a == lib.sort builtins.lessThan b;
  apps = lib.filterAttrs (_: m: m.kind == "app" || m.runs != { }) fleet.moduleDefinitions;
  owned =
    id: option:
    lib.concatMap (
      d: lib.optional (lib.hasInfix "/modules/${id}/" d.file) d.value
    ) option.definitionsWithLocations;
  check =
    id: m:
    let
      actual = inv.${id};
      n = m.native or { };
      generic = m.services ? web;
      named =
        source: map (k: "${id}-${k}") (names (lib.filterAttrs (_: s: s.source == source) m.secrets));
      # One the app can do without is there or it is not.
      optional = map (k: "${id}-${k}") (names (lib.filterAttrs (_: s: !(s.required or true)) m.secrets));
      state =
        path:
        if lib.hasPrefix "data:" path then
          let
            parts = lib.splitString "/" (lib.removePrefix "data:" path);
          in
          lib.concatStringsSep "/" ([ fleet.data.${lib.head parts} ] ++ lib.tail parts)
        else
          path;
      unit =
        name:
        lib.findFirst (k: lib.hasSuffix "@" k && lib.hasPrefix ((lib.removeSuffix "@" k) + "-") name) name (
          n.units or [ ]
        );
      routes =
        (n.routes or { })
        // lib.optionalAttrs generic {
          ${id} = {
            inherit (m.services.web) run port;
            auth = if m.services.web.signIn == "box" then "oidc" else "none";
            probe = m.services.web.healthPath;
          };
        };
      listeners = lib.concatMap (
        d:
        lib.concatLists (
          lib.mapAttrsToList (
            exit: entries:
            map (v: {
              inherit exit;
              inherit (v) name;
              probe = v.healthPath or "default";
            }) entries
          ) d
        )
      ) (owned id options.fleet.services.exitListeners);
      require = label: valid: lib.assertMsg valid "${id}: manifest disagrees with ${label}";
      checkRun =
        key: run:
        let
          r = config.virtualisation.oci-containers.containers.${key};
          component = m.components.${run.component};
          volume =
            v:
            let
              parts = lib.splitString ":" v;
            in
            {
              target = builtins.elemAt parts 1;
              mode = if lib.length parts > 2 then builtins.elemAt parts 2 else "";
            };
          expected =
            map (k: {
              inherit (m.resources.${k}) target;
              mode =
                m.resources.${k}.mode or (
                  if
                    lib.any (w: m.resources.${k} ? ${w}) [
                      "text"
                      "asset"
                      "repository"
                    ]
                  then
                    "ro"
                  else
                    ""
                );
            }) run.mounts
            ++ lib.optionals (run.externalRoots or false) (
              map (target: {
                inherit target;
                mode = "";
              }) fleet.${id}.externalRoots
            );
        in
        require "${key} mounts" (
          expected == map volume (
            # What another module mounts in it (the proxy's certificates) is
            # that module's.
            if m ? native then
              r.volumes
            else
              lib.concatMap (d: d.${key}.volumes or [ ]) (
                owned id options.virtualisation.oci-containers.containers
              )
          )
        )
        && require "${key} environment" (
          lib.all (k: r.environment.${k} or null == run.environment.${k}) (names run.environment)
        )
        && require "${key} dependencies" (same (run.dependsOn or [ ]) r.dependsOn)
        && require "${key} published ports" (
          same (run.ports or [ ]) (map (p: lib.last (lib.splitString ":" p)) r.ports)
        )
        && require "${key} image" (
          if component ? build then
            lib.hasPrefix "localhost/${component.build}:" r.image
          else
            r.image == fleet.images.${component.pin}
        );
    in
    if !actual.enabled then
      require "disabled runs" (actual.runs == { })
    else
      require "container ownership" (names actual.runs == names m.runs)
      && lib.all (k: checkRun k m.runs.${k}) (names m.runs)
      && require "state" (
        same actual.state (
          map state (
            n.state
              or (lib.mapAttrsToList (k: r: if r ? data then "data:${r.data}" else r.state or "${id}/${k}") (
                lib.filterAttrs (_: r: r ? uid && !(r ? option)) m.resources
              ))
          )
        )
      )
      && require "databases" (
        same actual.databases (n.databases or (lib.optional (named "database" != [ ]) id))
      )
      && require "secret slots" (
        same (lib.subtractLists optional actual.secretSlots) (
          lib.subtractLists optional (n.slots or (named "entered"))
        )
      )
      && require "registrations" (
        same actual.registrations (
          n.registrations or (lib.optional (generic && m.services.web.signIn == "box") id ++ names m.clients)
        )
      )
      && require "services" (
        same (lib.unique (map unit actual.unitContributions)) (
          n.units or (
            named "generated"
            ++ lib.optional (named "mail" != [ ]) "${id}-smtp-env"
            ++ lib.concatMap (
              r:
              lib.optional (
                m.runs.${r} ? waitsFor || lib.any (s: m.secrets.${s}.source == "mail") (m.runs.${r}.secrets or [ ])
              ) "podman-${r}"
            ) (names m.runs)
          )
        )
      )
      && require "timers" (
        same (lib.unique (lib.concatMap names (owned id options.systemd.timers))) (n.timers or [ ])
      )
      && require "web routes" (
        same actual.services (names routes)
        && lib.all (
          k:
          let
            w = fleet.webApps.${k};
            v = routes.${k};
          in
          (if w.serviceName == null then id else w.serviceName) == v.run
          && w.port == (v.port or null)
          && w.auth == v.auth
          # `reach` is the engine's default; a module's `exposeRemotely`
          # setting is the host's own answer for the routes that follow it.
          && (
            !(v ? reach)
            || w.exposeRemotely == (v.reach == "tunnel")
            || w.exposeRemotely == (fleet.modules.${id}.exposeRemotely or null)
          )
          && (if w.healthPath == null then "default" else w.healthPath) == v.probe
        ) actual.services
      )
      && require "exit listeners" (
        same (map (v: v.name) listeners) (names (n.listeners or { }))
        && lib.all (v: n.listeners.${v.name} == removeAttrs v [ "name" ]) listeners
      );
in
lib.all (id: check id apps.${id}) (names apps)
