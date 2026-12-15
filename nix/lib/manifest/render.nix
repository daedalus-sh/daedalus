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
  state = name: "${config.fleet.stateRoot}/${id}/${name}";
  groups = m.settings.${web.groups};
in
assert lib.assertMsg (
  !m.multiple
  && m.kind == "app"
  && builtins.attrNames m.services == [ "web" ]
  && builtins.attrNames m.runs == [ id ]
  && builtins.attrNames m.settings == [ web.groups ]
  && m.secrets == { }
  && m.parts == [ ]
  && m.setup == [ ]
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
  options.fleet.modules.${id} = {
    enable = lib.mkEnableOption m.name;
    ${web.groups} = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      inherit (groups) default;
      description = groups.label;
    };
  };
  config = lib.mkIf cfg.enable {
    fleet.networkRuns.${id}.attachments = [ "traefik" ];
    fleet.statePaths = lib.mapAttrs' (
      name: resource:
      lib.nameValuePair (state name) (lib.optionalAttrs (resource.uid != 0) { inherit (resource) uid; })
    ) m.resources;
    fleet.webApps.${id} = {
      serviceName = web.run;
      inherit (web) port healthPath;
      auth = "oidc";
      authGroups = cfg.${web.groups};
    };
    fleet.ssoClients.${id} = {
      displayName = m.name;
      inherit (web) description;
      logo = dir + "/${m.icon}";
    };
    virtualisation.oci-containers.containers.${web.run} = mkRootlessContainer {
      image = pinnedImage image.pin image.repository;
      volumes = map (name: "${state name}:${m.resources.${name}.target}") run.mounts;
      inherit (run) environment;
    };
  };
}
