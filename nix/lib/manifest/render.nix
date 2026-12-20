# The first portable deployment shape: a singleton HTTP application whose
# only login is the platform gate. Reject other shapes before publishing.
dir:
{
  config,
  lib,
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
  state =
    name:
    if m.resources.${name} ? option then
      cfg.${m.resources.${name}.option}
    else
      "${config.fleet.stateRoot}/${id}/${name}";
  managed = lib.filterAttrs (_: r: !(r ? native)) m.resources;
  groups = m.settings.${web.groups};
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
  config = lib.mkIf cfg.enable {
    fleet.networkRuns.${id}.attachments = lib.mkIf (!(web.isolated or false)) [ "traefik" ];
    fleet.prometheusScrapes = lib.optional (m ? scrape) {
      job_name = id;
      metrics_path = m.scrape.path;
      scrape_interval = m.scrape.interval;
      static_configs = [ { targets = [ "${web.run}:${toString web.port}" ]; } ];
    };
    fleet.statePaths = lib.mapAttrs' (
      name: resource:
      lib.nameValuePair (state name) (lib.optionalAttrs (resource.uid != 0) { inherit (resource) uid; })
    ) (lib.filterAttrs (_: r: !(r ? option)) managed);
    fleet.webApps.${id} = {
      sitePolicy = lib.mkIf (web.allowPublic or false) {
        ownLogin = false;
        boxLogin = true;
        allowPublic = true;
      };
      authBypassRule = lib.mkIf (
        web ? unauthenticatedGet
      ) "Method(`GET`) && Path(`${web.unauthenticatedGet}`)";
      serviceName = web.run;
      inherit (web) port healthPath;
      auth = "oidc";
      authGroups = cfg.${web.groups};
    };
    fleet.ssoClients.${id} = {
      displayName = lib.mkIf (!(web.isolated or false)) m.name;
      inherit (web) description;
      logo = lib.mkIf (builtins.pathExists (dir + "/${m.icon}")) (dir + "/${m.icon}");
    };
    virtualisation.oci-containers.containers.${web.run} = mkRootlessContainer {
      image = pinnedImage image.pin image.repository;
      volumes = map (name: "${state name}:${m.resources.${name}.target}") (
        lib.filter (k: managed ? ${k}) run.mounts
      );
      inherit (run) environment;
    };
  };
}
