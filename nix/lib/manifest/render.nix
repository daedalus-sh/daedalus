# A module that is only its module.json: its programs, one of them behind the
# platform's proxy, or none. The resolver (agent/plan) makes it an entry in the plan,
# and refuses words that need code; what runs is built from the plan alone
# (../plan/nixos.nix). What the control plane reads about the app comes from the
# manifest directly.
dir:
{
  config,
  lib,
  mkDotenvSecret,
  mkRootlessContainer,
  mkSecretRender,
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
  # The commit of a repository's file, which the site chooses.
  options = lib.concatMap (r: lib.optional (r ? option) r.option) (lib.attrValues m.resources);
  types = {
    boolean = lib.types.bool;
    string = lib.types.str;
    stringList = lib.types.listOf lib.types.str;
  };
  settings = lib.genAttrs (lib.attrNames m.settings) (name: cfg.${name});
  # The words of its own files, for the names in them.
  files = lib.genAttrs (lib.concatMap (r: lib.optional (r ? asset) r.asset) (
    lib.attrValues m.resources
  )) (file: builtins.readFile (dir + "/${file}"));
in
assert lib.assertMsg (
  !(m ? native)
  && lib.all (r: !(r ? native) && (!(r ? kind) || r ? uid || r ? owner)) (lib.attrValues m.resources)
  && lib.all (s: types ? ${s.type}) (lib.attrValues m.settings)
  && !(m ? agent)
) "${id}: unsupported application shape";
{
  options.fleet.modules.${id} =
    lib.genAttrs options (
      option:
      let
        r = lib.findFirst (r: r.option or null == option) null (lib.attrValues m.resources);
      in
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
  config = lib.mkMerge [
    { fleet.placeable.${id} = { inherit settings files; }; }
    (lib.mkIf cfg.enable (
      lib.mkMerge [
        {
          fleet.planned.${id} = {
            inherit files;
            settings = settings // lib.genAttrs options (name: cfg.${name});
            entered = lib.attrNames (
              lib.filterAttrs (
                name: s:
                s.source == "entered" && builtins.pathExists (fleet.site.moduleVault + "/${id}/${name}.sops")
              ) m.secrets
            );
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
          inherit (import ./here.nix { inherit lib fleet; }) placeOf;
          inherit (fleet) machineState;
          inherit (fleet.allocations) subnet;
          front = fleet.front.apps;
          peer =
            run: to:
            let
              link = fleet.networkPlan.${run}.peers.${to.run} or null;
              inherit (link) address;
            in
            # A private link where there is one, else the bridge they share.
            if link == null then
              {
                host = to.run;
                inherit (to) port;
              }
            else
              assert address.protocol == "tcp";
              {
                inherit (address) host port;
              };
          proxy =
            bridge:
            fleet.bridgeSubnets.${bridge}
              or (throw "${id} asks for home.proxy, and its network ${bridge} has no subnet of its own. Say one (`subnet`).");
          secretPath = name: config.sops.secrets.${name}.path;
          vault = fleet.site.moduleVault;
          asset = file: dir + "/${file}";
        } id fleet.plans.${config.networking.hostName}.apps.${id})
      ]
    ))
  ];
}
