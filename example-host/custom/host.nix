# Who owns this machine, and where its configuration and its key are. Written
# once by `daedalus-init`; from here on it is yours.
{
  fleet = {
    operator = {
      user = "alice";
      uid = 1000;
    };
    # The apps run as an account of their own, made here, which can sign in to
    # nothing and cannot read your files.
    appsUser.user = "daedalus-apps";
    config.repo = "/etc/nixos";
    # Daedalus is updated from its own pages, when you say so.
    autoupgrade.enable = false;
  };

  users.users.alice = {
    isNormalUser = true;
    uid = 1000;
    extraGroups = [ "wheel" ];
    # What runs here keeps running when nobody is signed in.
    linger = true;
  };

  # The key that opens the secrets in site/vault. It never leaves this machine.
  sops.age = {
    keyFile = "/var/lib/sops-nix/key.txt";
    sshKeyPaths = [ ];
  };

  nix.settings.experimental-features = [
    "nix-command"
    "flakes"
  ];
}
