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
  mkSecretRender,
  pinnedImage,
  pkgs,
  ...
}:
let
  reader = import ./. { inherit lib; };
  m = reader.load dir;
  inherit (m) id;
  inherit (config) fleet;
  cfg = fleet.modules.${id};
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
  !(m ? native)
  && lib.all (
    r:
    !(r ? ports || r ? dependsOn || r ? externalRoots)
    && m.components.${r.component} ? repository
    && m.components.${r.component} ? pin
  ) (lib.attrValues m.runs)
  && !m.multiple
  && lib.all (r: !(r ? native) && (!(r ? option) || r ? repository || r.uid == 0)) (
    lib.attrValues m.resources
  )
  && removeAttrs m.services [ "web" ] == { }
  && builtins.attrNames m.runs == [ id ]
  && lib.all (s: types ? ${s.type}) (lib.attrValues m.settings)
  && m.parts == [ ]
  && !(m ? agent)
) "${id}: unsupported application shape";
{
  options.fleet.modules.${id} =
    lib.genAttrs (lib.concatMap (r: lib.optional (r ? option) r.option) (lib.attrValues m.resources)) (
      option:
      let
        r = lib.findFirst (r: r.option or null == option) null (lib.attrValues m.resources);
      in
      if r ? repository then
        {
          rev = lib.mkOption {
            type = lib.types.str;
            example = "f2961d6…";
            description = "The ${r.repository} commit ${m.name} takes ${r.path} from.";
          };
          hash = lib.mkOption {
            type = lib.types.str;
            example = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
            description = "SRI hash of that commit's source tree.";
          };
        }
      else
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
          commit = name: cfg.${m.resources.${name}.option};
          service = other: fleet.moduleDefinitions.${other}.services.web;
          fact =
            name:
            {
              host = fleet.webApps.${id}.hostname;
              boxName = config.networking.hostName;
              timezone = config.time.timeZone;
              issuer = fleet.sso.issuerUrl;
              databaseHost = "pg";
              mailHost = fleet.mail.smtpHost;
              mailPort = toString fleet.mail.smtpPort;
              mailSender = fleet.mail.sender;
              mailMailbox = "${m.name} <${fleet.mail.sender}>";
            }
            .${name};
          entered = name: builtins.pathExists (fleet.site.moduleVault + "/${id}/${name}.sops");
          url = path: "https://${fleet.webApps.${id}.hostname}${lib.optionalString (path != "/") path}";
        };
        fleet.daedalus.metricInputs = lib.mapAttrs' (
          name: input: lib.nameValuePair input name
        ) m.metricInputs;
        fleet.daedalus.calls = lib.optionalAttrs (m ? calls) { ${id} = m.calls; };
      }
      (runner.render {
        inherit
          mkRootlessContainer
          mkDotenvSecret
          mkSecretRender
          pkgs
          ;
        mailPassword = config.sops.secrets."mail-relay-password".path;
        database = fleet.appDatabases.${id}.envFile;
        attached =
          run: map (spec: lib.head (lib.splitString ":" spec)) fleet.networkRuns.${run}.attachments;
        clientLogo = name: fleet.ssoClients.${name}.logo;
        inherit (fleet) machineState operator baseDomain;
        inherit (fleet.allocations) subnet;
        peer =
          run: name:
          let
            inherit (fleet.networkPlan.${run}.peers.${name}) address;
          in
          assert address.protocol == "tcp";
          "http://${address.host}:${toString address.port}";
        secretPath = name: config.sops.secrets.${name}.path;
        vault = fleet.site.moduleVault;
        asset = file: dir + "/${file}";
      } id fleet.plans.${config.networking.hostName}.apps.${id})
    ]
  );
}
