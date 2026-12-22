# A module that is only its module.json: one container behind the platform's
# proxy, or none of it. Reject other shapes before publishing.
# The manifest becomes an entry in the plan (../plan/resolve.nix), and what
# runs is built from the plan alone (../plan/nixos.nix). What the control
# plane reads about the app comes from the manifest directly.
dir:
{
  config,
  lib,
  mkDotenvSecret,
  mkRootlessContainer,
  pinnedImage,
  ...
}:
let
  reader = import ./. { inherit lib; };
  m = reader.load dir;
  inherit (m) id;
  inherit (config) fleet;
  cfg = fleet.modules.${id};
  managed = lib.filterAttrs (_: r: !(r ? native)) m.resources;
  runner = import ../plan/nixos.nix { inherit lib; };
  # `<root>/<path>` under one of the machine's named data roots.
  data =
    path:
    let
      parts = lib.splitString "/" path;
    in
    lib.concatStringsSep "/" ([ fleet.data.${lib.head parts} ] ++ lib.tail parts);
  types = {
    boolean = lib.types.bool;
    string = lib.types.str;
    stringList = lib.types.listOf lib.types.str;
  };
in
assert lib.assertMsg (
  (!(m ? native) || builtins.attrNames m.native.requires == [ "identity" ])
  && lib.all (
    r:
    !(r ? ports || r ? dependsOn || r ? externalRoots)
    && m.components.${r.component} ? repository
    && m.components.${r.component} ? pin
  ) (lib.attrValues m.runs)
  && !m.multiple
  && lib.all (r: !(r ? mode) && (!(r ? option) || r.uid == 0)) (lib.attrValues managed)
  && builtins.attrNames m.services == [ "web" ]
  && builtins.attrNames m.runs == [ id ]
  && lib.all (s: types ? ${s.type}) (lib.attrValues m.settings)
  && m.secrets == { }
  && m.parts == [ ]
  # Steps are shown, not run; a vault slot would be a secret this shape has none of.
  && lib.all (s: !(s ? slot)) m.setup
  && m.provides == { }
  && !(m ? agent)
) "${id}: unsupported application shape";
{
  options.fleet.modules.${id} =
    lib.genAttrs (lib.concatMap (r: lib.optional (r ? option) r.option) (lib.attrValues m.resources)) (
      _:
      lib.mkOption {
        type = lib.types.str;
        description = "Existing operator-owned directory for ${m.name}.";
      }
    )
    // lib.mapAttrs (
      _: s:
      lib.mkOption {
        type = types.${s.type};
        inherit (s) default;
        description = s.label;
      }
    ) m.settings
    // {
      enable = lib.mkEnableOption m.name;
    };
  config = lib.mkIf cfg.enable (
    lib.mkMerge [
      {
        fleet.planned.${id} = import ../plan/resolve.nix { inherit lib; } m {
          image =
            name:
            let
              component = m.components.${m.runs.${name}.component};
            in
            pinnedImage component.pin component.repository;
          folder =
            name:
            let
              r = m.resources.${name};
            in
            if r ? option then
              cfg.${r.option}
            else if r ? data then
              data r.data
            else
              "${fleet.stateRoot}/${r.state or "${id}/${name}"}";
          setting = name: cfg.${name};
          url = path: "https://${fleet.webApps.${id}.hostname}${lib.optionalString (path != "/") path}";
        };
        fleet.daedalus.metricInputs = lib.mapAttrs' (
          name: input: lib.nameValuePair input name
        ) m.metricInputs;
      }
      (runner.render {
        inherit mkRootlessContainer mkDotenvSecret;
        inherit (fleet.allocations) subnet;
        secretPath = name: config.sops.secrets.${name}.path;
        vault = fleet.site.moduleVault;
        asset = file: dir + "/${file}";
      } id fleet.plans.${config.networking.hostName}.apps.${id})
    ]
  );
}
