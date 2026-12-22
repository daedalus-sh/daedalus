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
  # resource ID -> the commit (`rev`, `hash`) this site takes the file at
  commit,
  # entered secret -> whether this site has it
  entered,
  # a word of the schema's `facts` -> what it is on this site
  fact,
  # module -> its web service
  service,
  # path -> its URL on the app's own hostname
  url,
}:
let
  web = m.services.web or { };
  box = web.signIn or null == "box";
  when = lib.optionalAttrs;
  # A native resource (a generated file, a socket) comes from the app's own
  # module, which `native` below asks the machine for.
  folders = lib.filterAttrs (_: r: r ? uid || r ? data) m.resources;
  files = lib.filterAttrs (_: r: r ? text || r ? asset || r ? repository) m.resources;
  # An entered secret the app can do without is left out where it is missing.
  secrets = lib.filterAttrs (
    name: s: s.source != "entered" || (s.required or true) || entered name
  ) m.secrets;
  metrics = {
    path = m.scrape.path or "/metrics";
  }
  // when (m.scrape ? interval) { inherit (m.scrape) interval; };
in
{
  inherit (m) name icon;
  folders = lib.mapAttrs (
    id: r:
    {
      path = folder id;
    }
    // when (r ? uid) { owner = r.uid; }
    // when (r ? gid) { group = r.gid; }
    // when (r ? option || !(r ? uid)) { given = true; }
  ) folders;
}
// when (files != { }) {
  files = lib.mapAttrs (
    name: r:
    lib.getAttrs (lib.filter (k: r ? ${k}) [
      "text"
      "asset"
      "peers"
      "repository"
      "path"
    ]) r
    // when (r ? repository) { inherit (commit name) rev hash; }
  ) files;
}
// when (secrets != { }) {
  secrets = lib.mapAttrs (_: s: removeAttrs s [ "required" ]) secrets;
}
// {
  runs = lib.mapAttrs (
    id: r:
    {
      image = image id;
      environment =
        r.environment
        // lib.mapAttrs (
          _: f:
          if lib.hasPrefix "url" f then
            url ("/" + lib.removePrefix "/" (lib.removePrefix "url" f))
          else
            fact f
        ) (r.environmentFrom or { });
      mounts = map (
        name:
        {
          ${if folders ? ${name} then "folder" else "file"} = name;
          inherit (m.resources.${name}) target;
        }
        // when (m.resources.${name}.mode or "rw" == "ro") { readOnly = true; }
      ) (lib.filter (name: folders ? ${name} || files ? ${name}) r.mounts);
    }
    // when (r ? secrets) { secrets = lib.filter (name: secrets ? ${name}) r.secrets; }
    // when (r ? limits) { inherit (r) limits; }
    // when (r.waitsForSignIn or false) { waitsForSignIn = true; }
    // when (r ? waitsFor) {
      waitsFor = {
        inherit (service r.waitsFor.module) run port;
        inherit (r.waitsFor) path;
      };
    }
  ) m.runs;
  addresses =
    when (m.scrape or { } ? port) {
      metrics = {
        inherit (m.scrape) run port;
        inherit metrics;
      };
    }
    // when (web != { }) {
      web = {
        inherit (web) run port;
        health = web.healthPath;
      }
      // when (web.isolated or false) { isolated = true; }
      // when (web ? subnet) { inherit (web) subnet; }
      // when (web ? healthKey) { inherit (web) healthKey; }
      // when (m ? scrape && !(m.scrape ? port)) { inherit metrics; };
    };
}
// when (web != { }) {
  route = {
    address = "web";
  }
  // when (web ? host) { inherit (web) host; }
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
  // when (web ? signedInAs) {
    as = {
      inherit (web.signedInAs) header;
    }
    // (
      if web.signedInAs ? claim then
        { inherit (web.signedInAs) claim; }
      else
        { user = web.signedInAs.user or (setting web.signedInAs.setting); }
    );
  };
}
// when (m.clients != { }) {
  clients = lib.mapAttrs (
    _: c:
    {
      inherit (c) name description;
      callbacks = map url c.callbacks;
    }
    // when (c ? groups) { groups = setting c.groups; }
    // when (c ? credentials) { inherit (c) credentials; }
    // when (!(c.pkce or true)) { withoutPkce = true; }
    // when (c ? launch) { launch = url c.launch; }
    // when (c ? logout) { logout = map url c.logout; }
  ) m.clients;
}
// when (m.dashboards != { }) { inherit (m) dashboards; }
// when (m ? native) { native = m.native.requires; }
