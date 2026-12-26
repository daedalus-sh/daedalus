# The two accounts of a test host, for a VM that is given only some of its
# units: the person's, and the one its apps run as, as the host makes them.
config:
let
  inherit (config.fleet) operator appsUser;
  of = name: config.users.users.${name};
  ranges = name: { inherit (of name) subUidRanges subGidRanges; };
in
assert appsUser.separate;
{
  users.${operator.user} = {
    isNormalUser = true;
    inherit (operator) uid;
    inherit (of operator.user) extraGroups;
    linger = true;
  }
  // ranges operator.user;
  users.${appsUser.user} = {
    inherit (of appsUser.user)
      isSystemUser
      uid
      group
      home
      homeMode
      createHome
      linger
      extraGroups
      ;
  }
  // ranges appsUser.user;
  groups.${appsUser.group} = { inherit (config.users.groups.${appsUser.group}) gid; };
}
