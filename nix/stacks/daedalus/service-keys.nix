# The secrets the control plane's sealed readers take their keys from: the
# host's one service-keys file (site/vault/modules/daedalus/service-keys.sops)
# and, once set from Settings › Integrations, the Vercel token. Declared here
# and read by the renders of the readers that need them alone (controller.nix,
# modules-reader.nix, deploy-reader.nix, actions-grant.nix), each into a file
# of its own. Part of the daedalus stack (daedalus.nix holds the switch);
# never imports its siblings.
{
  config,
  lib,
  mkDotenvSecret,
  ...
}:

let
  storePath = config.fleet.site.moduleVault + "/daedalus/service-keys.sops";
  storeFile = if builtins.pathExists storePath then storePath else null;

  # Settings › Integrations seals it into site/vault/. Until that first Apply
  # there is no file, nothing is declared, and the Apps page says Vercel is
  # not connected.
  vercelVault = "${config.fleet.site.runtimeSource}/vault/vercel-api-token.sops";
in
{
  config = lib.mkIf config.fleet.modules.daedalus.enable {
    sops.secrets."daedalus-service-keys" = lib.mkIf (storeFile != null) (mkDotenvSecret storeFile);
    sops.secrets."vercel-api-token" = lib.mkIf (builtins.pathExists vercelVault) {
      sopsFile = vercelVault;
      format = "binary";
    };
  };
}
