# Accounts: a credential in the vault, and what uses it (Settings › Accounts,
# wave 6.6.4). Cloudflare, GitHub and Vercel are not modules: no switch
# turns one on. An account names its vault entries; what uses it is read from
# provenance, never declared twice: every module or stack whose file defines
# one of those secrets or templates (its restart list, its owner), where that
# definition is live. A value never leaves the vault: only names are read.
{ lib, ... }:
{
  options.fleet.accounts = lib.mkOption {
    type = lib.types.attrsOf (
      lib.types.submodule {
        options = {
          label = lib.mkOption {
            type = lib.types.str;
            description = "The account's name on the screen.";
          };
          secrets = lib.mkOption {
            type = lib.types.listOf lib.types.str;
            default = [ ];
            description = "`sops.secrets` names that hold the credential.";
          };
          templates = lib.mkOption {
            type = lib.types.listOf lib.types.str;
            default = [ ];
            description = "`sops.templates` names rendered from it.";
          };
          settings = lib.mkOption {
            type = lib.types.nullOr lib.types.str;
            default = null;
            description = "The Settings tab where the credential is replaced.";
          };
        };
      }
    );
    default = { };
    description = "Third-party accounts the box holds credentials for, by id.";
  };

  config.fleet.accounts = {
    cloudflare = {
      label = "Cloudflare";
      secrets = [ "cloudflare-api-token" ];
      templates = [ "cloudflare-api-token.env" ];
      settings = "integrations";
    };
    github = {
      label = "GitHub";
      secrets = [
        "github-app-pem"
        "github-app-webhook-secret"
      ];
      settings = "integrations";
    };
    vercel = {
      label = "Vercel";
      secrets = [ "vercel-api-token" ];
      settings = "integrations";
    };
  };
}
