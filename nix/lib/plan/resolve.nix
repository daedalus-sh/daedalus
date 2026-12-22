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
  # path -> its URL on the app's own hostname
  url,
}:
let
  web = m.services.web;
  box = web.signIn == "box";
  when = lib.optionalAttrs;
  # A native resource (a generated file, a socket) comes from the app's own
  # module, which `native` below asks the machine for.
  folders = lib.filterAttrs (_: r: r ? uid) m.resources;
  files = lib.filterAttrs (_: r: r ? text) m.resources;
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
}
// when (files != { }) { files = lib.mapAttrs (_: r: { inherit (r) text; }) files; }
// {
  runs = lib.mapAttrs (id: r: {
    image = image id;
    inherit (r) environment;
    mounts = map (name: {
      ${if folders ? ${name} then "folder" else "file"} = name;
      inherit (m.resources.${name}) target;
    }) (lib.filter (name: folders ? ${name} || files ? ${name}) r.mounts);
  }) m.runs;
  addresses.web = {
    inherit (web) run port;
    health = web.healthPath;
  }
  // when (web.isolated or false) { isolated = true; }
  // when (web ? subnet) { inherit (web) subnet; }
  // when (m ? scrape) { metrics = m.scrape; };
  route = {
    address = "web";
  }
  // when (web.allowPublic or false) { mayBePublic = true; }
  // when (web ? remote && setting web.remote) { remote = true; };
}
// when box {
  signIn = {
    address = "web";
    inherit (web) description;
    groups = setting web.groups;
  }
  // when (web ? unauthenticatedGet) { openGet = web.unauthenticatedGet; }
  // when (web ? open) { inherit (web) open; }
  // when (web ? signedInAs) { as = web.signedInAs; };
}
// when (m.clients != { }) {
  clients = lib.mapAttrs (
    _: c:
    {
      inherit (c) name description;
      callbacks = map url c.callbacks;
    }
    // when (c ? launch) { launch = url c.launch; }
    // when (c ? logout) { logout = map url c.logout; }
  ) m.clients;
}
// when (m ? native) { native = m.native.requires; }
