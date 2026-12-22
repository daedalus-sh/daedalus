# The one resolver: a manifest and this site's facts to the app's entry in
# its machine's plan. An optional field is left out when unused, so its
# presence is the request for it. Never a secret's value.
{ lib }:
m:
{
  # run ID -> complete image reference
  image,
  # resource ID -> absolute path on the machine
  folder,
  # setting ID -> chosen value
  setting,
}:
let
  web = m.services.web;
  when = lib.optionalAttrs;
  # A native resource (a generated file, a socket) comes from the app's own
  # module, which `native` below asks the machine for.
  folders = lib.filterAttrs (_: r: !(r ? native)) m.resources;
in
{
  inherit (m) name icon;
  folders = lib.mapAttrs (
    id: r:
    {
      path = folder id;
      owner = r.uid;
    }
    // when (r ? option) { given = true; }
  ) folders;
  runs = lib.mapAttrs (id: r: {
    image = image id;
    inherit (r) environment;
    mounts = map (name: {
      folder = name;
      inherit (folders.${name}) target;
    }) (lib.filter (name: folders ? ${name}) r.mounts);
  }) m.runs;
  addresses.web = {
    inherit (web) run port;
    health = web.healthPath;
  }
  // when (web.isolated or false) { isolated = true; }
  // when (m ? scrape) { metrics = m.scrape; };
  signIn = {
    address = "web";
    inherit (web) description;
    groups = setting web.groups;
  }
  // when (web ? unauthenticatedGet) { openGet = web.unauthenticatedGet; };
  route = {
    address = "web";
  }
  // when (web.allowPublic or false) { mayBePublic = true; };
}
// when (m ? native) { native = m.native.requires; }
