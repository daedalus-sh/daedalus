# The home in rows (agent/plan/src/rows.rs), made from what this machine has:
# it is the only computer that runs apps, so everything lives here, and nothing
# has moved yet. Nothing in this file may come from what a plan becomes.
{ lib }:
config:
let
  inherit (config) fleet;
  machine = config.networking.hostName;
  # Nothing has moved, so every number is the first.
  at = home: {
    inherit home;
    number = 1;
  };
  offers = role: (fleet.offers.${role}.run or null) != null;
in
rec {
  inherit machine at;
  hasDoor = offers "ingress";

  # A domain and the account that answers for it.
  domains.${fleet.baseDomain} = if fleet.cloudflare.tokenEnvFile != null then "cloudflare" else null;

  # What this machine does for the home.
  jobs = lib.genAttrs (
    lib.optionals fleet.modules.daedalus.enable [
      "settings"
      "builds"
    ]
    ++ lib.optional (fleet.sso.issuerUrl != "") "sign-in"
    ++ lib.optional (offers "database") "database/${machine}"
    ++ lib.optional hasDoor "door/${machine}"
  ) (_: at machine);

  # Where the home's sign-in answers.
  signIn = lib.optional (fleet.sso.issuerUrl != "" && hasDoor) {
    name = lib.removePrefix "https://" fleet.sso.issuerUrl;
    app = "sign-in";
  };

  # Names to rows. Two things at one name are refused here, where both are
  # still known.
  addresses = lib.zipAttrsWith (
    name: rows:
    if lib.length rows > 1 then
      throw "${(lib.elemAt rows 1).app}: its address ${name} is taken by ${(lib.head rows).app}. Choose another name for one of them"
    else
      lib.head rows
  );
  toAddress = a: {
    ${a.name} = removeAttrs a [ "name" ] // {
      door = machine;
    };
  };
}
