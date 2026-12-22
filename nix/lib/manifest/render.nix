# The first portable deployment shape: a singleton HTTP application whose
# only login is the platform gate. Reject other shapes before publishing.
# The manifest becomes an entry in the plan (../plan/resolve.nix), and what
# is built comes from the plan alone (../plan/nixos.nix).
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
  cfg = config.fleet.modules.${id};
  web = m.services.web;
  run = m.runs.${web.run};
  image = m.components.${run.component};
  managed = lib.filterAttrs (_: r: !(r ? native)) m.resources;
  groups = m.settings.${web.groups};
  runner = import ../plan/nixos.nix { inherit lib; };
in
assert lib.assertMsg (
  ((web.isolated or false) == (m ? native))
  && (
    !(m ? native)
    || (
      builtins.attrNames m.native.requires == [ "identity" ] && builtins.pathExists (dir + "/module.nix")
    )
  )
  && !(run ? ports || run ? dependsOn || run ? externalRoots)
  && !m.multiple
  && image ? repository
  && image ? pin
  && lib.all (r: r ? uid && !(r ? mode) && (!(r ? option) || r.uid == 0)) (lib.attrValues managed)
  && m.kind == "app"
  && builtins.attrNames m.services == [ "web" ]
  && builtins.attrNames m.runs == [ id ]
  && builtins.attrNames m.settings == [ web.groups ]
  && m.secrets == { }
  && m.parts == [ ]
  # Steps are shown, not run; a vault slot would be a secret this shape has none of.
  && lib.all (s: !(s ? slot)) m.setup
  && m.provides == { }
  && !(m ? agent)
  &&
    builtins.attrNames m.needs == [
      "http"
      "login"
    ]
  && m.needs.http.role == "ingress"
  && m.needs.login.role == "sign-in"
  && lib.all (n: n.version == 1 && n.missing == "block") (lib.attrValues m.needs)
  && lib.sort builtins.lessThan run.mounts == builtins.attrNames m.resources
) "${id}: unsupported HTTP application shape";
{
  options.fleet.modules.${id} =
    lib.genAttrs (lib.concatMap (r: lib.optional (r ? option) r.option) (lib.attrValues m.resources)) (
      _:
      lib.mkOption {
        type = lib.types.str;
        description = "Existing operator-owned directory for ${m.name}.";
      }
    )
    // {
      enable = lib.mkEnableOption m.name;
      ${web.groups} = lib.mkOption {
        type = lib.types.listOf lib.types.str;
        inherit (groups) default;
        description = groups.label;
      };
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
            if m.resources.${name} ? option then
              cfg.${m.resources.${name}.option}
            else
              "${config.fleet.stateRoot}/${id}/${name}";
          setting = name: cfg.${name};
        };
      }
      (runner.render {
        inherit mkRootlessContainer mkDotenvSecret;
        secretPath = name: config.sops.secrets.${name}.path;
        vault = config.fleet.site.moduleVault;
        asset = file: dir + "/${file}";
      } id config.fleet.plans.${config.networking.hostName}.apps.${id})
    ]
  );
}
