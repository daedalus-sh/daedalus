# Import explicitly on a server with the operator's SSH key provisioned.
# Keep accounts, trusted subnets, hardware and boot policy on the host.
{ config, lib, ... }:
let
  inherit (lib) mkDefault;
in
{
  services.openssh = {
    enable = mkDefault true;
    settings = {
      PasswordAuthentication = mkDefault false;
      KbdInteractiveAuthentication = mkDefault false;
      PermitRootLogin = mkDefault "no";
      AllowUsers = mkDefault [ config.fleet.operator.user ];
    };
  };

  services.fail2ban = {
    enable = mkDefault true;
    maxretry = mkDefault 5;
    bantime = mkDefault "1h";
    bantime-increment = {
      enable = mkDefault true;
      maxtime = mkDefault "168h";
    };
  };

  zramSwap.enable = mkDefault true;

  services.journald.settings.Journal = {
    SystemMaxUse = mkDefault "2G";
    MaxRetentionSec = mkDefault "1month";
  };

  nix = {
    settings = {
      experimental-features = mkDefault [
        "nix-command"
        "flakes"
      ];
      auto-optimise-store = mkDefault true;
    };
    gc = {
      automatic = mkDefault true;
      dates = mkDefault "weekly";
      options = mkDefault "--delete-older-than 30d";
    };
    optimise = {
      automatic = mkDefault true;
      dates = mkDefault [ "weekly" ];
    };
  };
}
