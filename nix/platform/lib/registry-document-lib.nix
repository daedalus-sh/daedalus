# The managed envelope adds deploy settings beside the unchanged v2 Nix
# projection. Validate even the waiting entries, which mkApp never sees.
# Names of encrypted bundles are references, never data or arbitrary paths.
{
  lib,
  publicClientSettings ? { },
}:
text:
let
  doc = builtins.fromJSON text;
  inherit (builtins)
    isAttrs
    isBool
    isInt
    isList
    isString
    attrNames
    ;
  inherit (lib) all elem;
  shape =
    required: optional: obj:
    isAttrs obj
    && all (k: obj ? ${k}) required
    && all (k: elem k (required ++ optional)) (attrNames obj);
  exact = names: shape names [ ];
  nullable = test: x: x == null || test x;
  strings = xs: isList xs && all isString xs;
  stringMap = obj: isAttrs obj && all isString (builtins.attrValues obj);
  positive = n: isInt n && n > 0;
  unique = xs: builtins.length xs == builtins.length (lib.unique xs);
  environment =
    name: v:
    let
      pin = publicClientSettings.${name}.${v.key} or null;
      masked =
        builtins.match ".*(SECRET|PASSWORD|PASSWD|TOKEN|APIKEY|API_KEY|PEPPER|CREDENTIAL|DATABASE_URL|CONNECTION_STRING|DSN).*|.*_(KEY|PASS)|KEY" v.key
        != null;
    in
    exact [ "key" "value" "note" ] v
    && isString v.key
    && builtins.match "[A-Z][A-Z0-9_]*" v.key != null
    && isString v.value
    && (if pin == null then !masked else v.value != "" && builtins.hashString "sha256" v.value == pin)
    && nullable isString v.note;
  task =
    t:
    exact [ "id" "command" "schedule" "timeoutSec" ] t
    && isString t.id
    && builtins.match "[a-z0-9][a-z0-9-]{0,39}" t.id != null
    && strings t.command
    && t.command != [ ]
    && all (s: s != "") t.command
    && isString t.schedule
    && t.schedule != ""
    && positive t.timeoutSec;
  auth =
    a:
    shape [ "mode" ] [ "healthPath" "allowedGroups" "isolated" "bypassRule" ] a
    && elem a.mode [
      "proxy"
      "native"
      "none"
    ]
    && (a.mode != "proxy" || a ? healthPath)
    && (!(a ? healthPath) || (isString a.healthPath && lib.hasPrefix "/" a.healthPath))
    && strings (a.allowedGroups or [ ])
    && isBool (a.isolated or false)
    && isString (a.bypassRule or "");
  resources =
    r:
    exact [ "cpus" "memoryMb" "pids" ] r
    && nullable (n: (isInt n || builtins.isFloat n) && n > 0) r.cpus
    && nullable positive r.memoryMb
    && nullable positive r.pids;
  build =
    b:
    exact [ "buildOnBox" "buildStrategy" "buildPublish" "railpackEnv" ] b
    && isBool b.buildOnBox
    && elem b.buildStrategy [
      "auto"
      "railpack"
      "dockerfile"
    ]
    && elem b.buildPublish [
      "live"
      "candidate"
    ]
    && stringMap b.railpackEnv
    && all (
      key:
      elem key [
        "RAILPACK_PRUNE_DEPS"
        "RAILPACK_NODE_PLAYWRIGHT_INSTALL"
        "RAILPACK_NO_SPA"
        "RAILPACK_DISABLE_CACHES"
        "RAILPACK_SPA_OUTPUT_DIR"
        "RAILPACK_NODE_VERSION"
        "RAILPACK_BUILD_APT_PACKAGES"
        "RAILPACK_DEPLOY_APT_PACKAGES"
      ]
    ) (attrNames b.railpackEnv);
  services = [
    "postgres"
    "objectStorage"
    "litellm"
    "prometheus"
    "mail"
  ];
  entry =
    name: a:
    builtins.match "[a-z0-9]([a-z0-9-]{0,57}[a-z0-9])?" name != null
    && shape (
      services
      ++ [
        "stage"
        "deploy"
        "image"
        "hostname"
        "egress"
        "env"
        "tasks"
        "auth"
        "presentation"
        "resources"
        "notes"
        "sourceMode"
        "variables"
        "build"
      ]
    ) [ "awaitingImage" ] a
    && elem a.stage [
      "off"
      "lab"
      "live"
    ]
    && a.sourceMode == "registry"
    && isBool (a.awaitingImage or false)
    && all (k: isBool a.${k}) services
    && exact [ "enable" ] a.deploy
    && isBool a.deploy.enable
    && nullable isString a.image
    && nullable isString a.hostname
    && nullable (
      e:
      exact [ "container" "hostPort" ] e
      && isString e.container
      && e.container != ""
      && positive e.hostPort
      && e.hostPort <= 65535
    ) a.egress
    && isList a.env
    && all (environment name) a.env
    && unique (map (e: e.key) a.env)
    && isList a.tasks
    && all task a.tasks
    && unique (map (t: t.id) a.tasks)
    && auth a.auth
    && (a.auth.mode != "proxy" || a.stage != "off")
    && exact [ "description" ] a.presentation
    && isString a.presentation.description
    && resources a.resources
    && stringMap a.notes
    && build a.build
    && (!a.build.buildOnBox || !lib.hasInfix "-" name)
    && a.variables == { optionalBundle = "vault/apps/${name}-env.sops"; };
  # builtins.fromJSON alone accepts repeated keys. Requiring canonical
  # managed bytes catches even a duplicate whose value was identical.
  pretty =
    indent: value:
    let
      next = indent + "  ";
      wrap =
        left: right: pieces:
        if pieces == [ ] then
          left + right
        else
          left + "\n" + next + lib.concatStringsSep (",\n" + next) pieces + "\n" + indent + right;
    in
    if isAttrs value then
      wrap "{" "}" (lib.mapAttrsToList (k: v: builtins.toJSON k + ": " + pretty next v) value)
    else if isList value then
      wrap "[" "]" (map (pretty next) value)
    else
      builtins.toJSON value;
  canonical =
    "{\"managedBy\":\"daedalus\",\"version\":1,\n  \"apps\": "
    + pretty "  " doc.apps
    + ",\n  \"schemaVersion\": 2\n}\n";
in
if !(doc ? managedBy || doc ? version) then
  if
    (doc.schemaVersion or null) == 2
    && isAttrs (doc.apps or null)
    && all (a: isAttrs a && !(a ? build || a ? variables)) (builtins.attrValues doc.apps)
  then
    doc
  else
    throw "site/apps.json: unsupported legacy registry"
else if
  !(
    exact [ "managedBy" "version" "schemaVersion" "apps" ] doc
    && doc.managedBy == "daedalus"
    && doc.version == 1
    && doc.schemaVersion == 2
    && isAttrs doc.apps
  )
then
  throw "site/apps.json: invalid managed document or schema version"
else if
  !(lib.all (name: entry name doc.apps.${name} || throw "site/apps.json: invalid apps.${name}") (
    attrNames doc.apps
  ))
then
  throw "site/apps.json: invalid entries"
else if text != canonical then
  throw "site/apps.json: duplicate fields or noncanonical bytes"
else
  doc
