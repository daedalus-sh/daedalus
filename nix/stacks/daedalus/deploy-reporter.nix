# The write grant is never mounted into the reader. The reporter serves
# typed GitHub reports and an anonymous, single-use App creation exchange.
{
  config,
  lib,
  pkgs,
  hostUid,
  ...
}:
let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    mkAgent
    haveGithubApp
    githubAppField
    ;
  cfg = config.fleet.daedalus;
  dir = "/run/daedalus-report-binding";
  script = mkAgent {
    name = "daedalus-report-grant";
    runtimeInputs = [
      pkgs.openssl
      pkgs.curl
      pkgs.jq
      pkgs.coreutils
      pkgs.gnused
    ];
    vars = {
      PEM = config.sops.secrets."github-app-pem".path;
      CLIENT_ID = githubAppField "clientId";
      APP_ID = githubAppField "id";
      OWNER = githubAppField "owner";
      OWNER_ID = config.fleet.github.expectedOwnerId;
      OUT_DIR = dir;
      REPORTER_UID = hostUid cfg.adapterUids.reporter;
    };
    files = [
      ./host/github-lib.sh
      ./host/report-grant.sh
    ];
  };
  command = "${script}/bin/daedalus-report-grant";
  common = (import ../../platform/lib/hardening-lib.nix).hardening // {
    Type = "oneshot";
    TimeoutStartSec = "2min";
    UMask = "0077";
    ProtectSystem = "strict";
    ProtectHome = true;
    ReadWritePaths = [ "-${dir}" ];
    PrivateDevices = true;
    RestrictAddressFamilies = [
      "AF_UNIX"
      "AF_INET"
      "AF_INET6"
    ];
    RestrictNamespaces = true;
    SystemCallArchitectures = "native";
    CapabilityBoundingSet = [
      "CAP_CHOWN"
      "CAP_DAC_READ_SEARCH"
    ];
  };
in
{
  options.fleet.daedalus.deployReporter.enable =
    lib.mkEnableOption "GitHub check runs and deployments from the Rust deploy writer";
  config = lib.mkIf (config.fleet.modules.daedalus.enable && cfg.deployReporter.enable) {
    assertions = [
      {
        assertion = cfg.deployReader.enable && cfg.privateWeb && config.fleet.modules.app-db.enable;
        message = "The deploy reporter requires the deploy reader, the private controller web front and the app database: the deploy platform (daedalus-lib.nix directHook).";
      }
    ];
    systemd.tmpfiles.rules = lib.mkIf haveGithubApp [ "d ${dir} 0755 root root -" ];
    systemd.services.daedalus-report-binding = lib.mkIf haveGithubApp {
      description = "Retire the GitHub report grant when the writer stops";
      wantedBy = [ "multi-user.target" ];
      after = [ "network-online.target" ];
      wants = [ "network-online.target" ];
      serviceConfig = common // {
        RemainAfterExit = true;
        ExecStart = "${pkgs.coreutils}/bin/true";
        ExecStop = "${command} retire";
      };
    };
    # Only the existing fixed github-token verb may mint. Keep its one
    # schedule, key rotation and monitored failure surface. The controller
    # cannot choose a repository, scope or output location for this mint.
    systemd.services.daedalus-github-token = lib.mkIf haveGithubApp {
      after = [ "daedalus-report-binding.service" ];
      requires = [ "daedalus-report-binding.service" ];
      wantedBy = [ "multi-user.target" ];
      serviceConfig = {
        ExecStartPost = [ command ];
        ReadWritePaths = [ dir ];
        TimeoutStartSec = lib.mkForce "3min";
      };
    };
    fleet.daedalus.viewer.units = lib.mkIf haveGithubApp [ "daedalus-report-binding" ];
  };
}
