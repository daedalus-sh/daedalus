# The NixOS runner's build half: an app's entry in the plan to NixOS options.
# The entry says what to run and everything else here is how this machine
# does it. Reading anything about the app from elsewhere is a bug.
{ lib }:
{
  name = "nixos";

  # Every optional field too. The native effects come from the app's own
  # module, which only this machine imports.
  supports = {
    app = [
      "name"
      "icon"
      "folders"
      "runs"
      "addresses"
      "signIn"
      "clients"
      "route"
      "native"
    ];
    folder = [
      "path"
      "owner"
      "given"
    ];
    run = [
      "image"
      "environment"
      "mounts"
      "secrets"
      "limits"
    ];
    mount = [
      "folder"
      "target"
    ];
    limits = [
      "memoryMb"
      "cpus"
      "pids"
    ];
    address = [
      "run"
      "port"
      "health"
      "isolated"
      "subnet"
      "metrics"
    ];
    metrics = [
      "path"
      "interval"
    ];
    signIn = [
      "address"
      "description"
      "groups"
      "openGet"
    ];
    client = [
      "name"
      "description"
      "launch"
      "callbacks"
      "logout"
    ];
    route = [
      "address"
      "mayBePublic"
    ];
    native = (lib.importJSON ../manifest/schema.json).effects;
  };

  render =
    {
      mkRootlessContainer,
      mkDotenvSecret,
      # secret name -> its path once decrypted
      secretPath,
      # the site's sealed files, one folder per app
      vault,
      # a file of the catalog entry, by the name the plan gives it
      asset,
      # bridge -> the subnet it has here, else the one asked for
      subnet,
    }:
    id: app:
    let
      web = app.addresses.${app.route.address};
      isolated = web.isolated or false;
      gate = app ? signIn;
      logo = asset app.icon;
      limitFlags =
        limits:
        lib.optionals (limits ? memoryMb) [
          "--memory=${toString limits.memoryMb}m"
          "--memory-swap=${toString limits.memoryMb}m"
        ]
        ++ lib.optional (limits ? cpus) "--cpus=${toString limits.cpus}"
        ++ lib.optional (limits ? pids) "--pids-limit=${toString limits.pids}";
    in
    {
      # An isolated app gets its private bridge from the publish layer.
      fleet.networkRuns = lib.mapAttrs (_: _: {
        attachments = lib.mkIf (!isolated) [ "traefik" ];
      }) app.runs;
      fleet.prometheusScrapes = lib.optional (web ? metrics) {
        job_name = id;
        metrics_path = web.metrics.path;
        scrape_interval = web.metrics.interval;
        static_configs = [ { targets = [ "${web.run}:${toString web.port}" ]; } ];
      };
      fleet.statePaths = lib.mapAttrs' (
        _: f: lib.nameValuePair f.path (lib.optionalAttrs (f.owner != 0) { uid = f.owner; })
      ) (lib.filterAttrs (_: f: !(f.given or false)) app.folders);
      # The subnet the bridge was made with: an existing one keeps its address.
      fleet.bridgeSubnets = lib.optionalAttrs (web ? subnet) {
        "iso-${id}" = lib.mkDefault (subnet "iso-${id}" web.subnet);
      };
      fleet.webApps.${id} = {
        sitePolicy = lib.mkIf (app.route.mayBePublic or false) {
          ownLogin = false;
          boxLogin = true;
          allowPublic = true;
        };
        authBypassRule = lib.mkIf (
          app.signIn.openGet or null != null
        ) "Method(`GET`) && Path(`${app.signIn.openGet}`)";
        serviceName = web.run;
        inherit (web) port;
        healthPath = web.health;
        isolated = lib.mkIf isolated true;
        auth = lib.mkIf gate "oidc";
        authGroups = lib.mkIf gate app.signIn.groups;
      };
      fleet.ssoClients =
        lib.optionalAttrs gate {
          ${id} = {
            displayName = app.name;
            inherit (app.signIn) description;
            logo = lib.mkIf (builtins.pathExists logo) logo;
          };
        }
        // lib.mapAttrs (_: c: {
          displayName = c.name;
          inherit (c) description;
          launchURL = lib.mkIf (c ? launch) c.launch;
          callbackURLs = c.callbacks;
          logoutCallbackURLs = c.logout or [ ];
        }) (app.clients or { });
      # `<app>-<slot>` is the site's sealed file `<app>/<slot>.sops`.
      sops.secrets = lib.genAttrs (lib.concatMap (r: r.secrets or [ ]) (lib.attrValues app.runs)) (
        name: mkDotenvSecret (vault + "/${id}/${lib.removePrefix "${id}-" name}.sops")
      );
      virtualisation.oci-containers.containers = lib.mapAttrs (
        _: run:
        mkRootlessContainer {
          inherit (run) image environment;
          volumes = map (m: "${app.folders.${m.folder}.path}:${m.target}") run.mounts;
          environmentFiles = map secretPath (run.secrets or [ ]);
          extraOptions = limitFlags (run.limits or { });
        }
      ) app.runs;
    };
}
