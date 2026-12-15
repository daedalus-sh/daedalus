{ lib }:
let
  schema = lib.importJSON ./schema.json;
  fail = path: message: throw "module.json ${path}: ${message}";
  require = path: ok: if ok then true else fail path "invalid value";
  id = v: builtins.isString v && builtins.match "[a-zA-Z0-9][a-zA-Z0-9_-]*" v != null;
  pathOK =
    v: builtins.isString v && lib.hasPrefix "/" v && !(builtins.elem ".." (lib.splitString "/" v));
  predicates = {
    inherit id;
    literal = builtins.isString;
    integer = builtins.isInt;
    boolean = builtins.isBool;
    string = x: builtins.isString x && x != "";
    list = x: builtins.isList x && lib.all builtins.isString x;
    value = _: true;
  };
  validate =
    path: kind: v:
    if predicates ? ${kind} then
      require path (predicates.${kind} v)
    else if !builtins.isAttrs v then
      fail path "expected object"
    else if lib.hasPrefix "map:" kind then
      lib.all (
        k: require "${path}.${k}" (id k) && validate "${path}.${k}" (lib.removePrefix "map:" kind) v.${k}
      ) (builtins.attrNames v)
    else
      let
        fields = if kind == "manifest" then schema.fields else schema.records.${kind};
      in
      lib.all (k: v ? ${k} || fail "${path}.${k}" "required") (schema.required.${kind} or [ ])
      && lib.all (
        k: validate "${path}.${k}" (fields.${k} or (fail "${path}.${k}" "unknown field")) v.${k}
      ) (builtins.attrNames v);
  accepts =
    spec: value:
    let
      number =
        builtins.isInt value
        && (!(spec ? min) || value >= spec.min)
        && (!(spec ? max) || value <= spec.max);
      cases = {
        inherit (predicates) boolean;
        integer = number;
        duration = number && value >= 0; # milliseconds
        string = builtins.isString;
        enum = x: builtins.elem x (spec.choices or [ ]);
        stringList = predicates.list;
        path = pathOK;
        reference =
          x:
          builtins.isAttrs x
          &&
            builtins.attrNames x == [
              "id"
              "kind"
            ]
          && x.kind == (spec.target or null)
          && id x.id;
      };
      check = cases.${spec.type} or false;
    in
    if builtins.isFunction check then check value else check;
  read =
    folder: source:
    let
      raw = import ../../platform/lib/unique-json.nix { inherit lib; } source;
      m = schema.defaults // raw;
      each =
        field: f: lib.all (k: f "root.${field}.${k}" m.${field}.${k}) (builtins.attrNames m.${field});
    in
    assert validate "root" "manifest" raw;
    assert require "root.version" (m.version == schema.version);
    assert require "root.id" (id folder && m.id == folder);
    assert require "root.kind" (builtins.elem m.kind schema.kinds);
    assert require "root.icon" (
      !(lib.hasPrefix "/" m.icon) && !(builtins.elem ".." (lib.splitString "/" m.icon))
    );
    assert each "settings" (
      p: s:
      require "${p}.scope" (
        builtins.elem s.scope [
          "box"
          "machine"
        ]
      )
      && require "${p}.type" (builtins.elem s.type schema.settings)
      && require "${p}.default" (accepts s s.default)
    );
    assert each "needs" (
      p: n:
      require p (
        lib.count (k: n ? ${k}) [
          "module"
          "role"
          "capability"
        ] == 1
        && n.version > 0
        && builtins.elem n.missing [
          "block"
          "degrade"
        ]
      )
    );
    assert each "runs" (
      p: r:
      require "${p}.component" (m.components ? ${r.component})
      && require "${p}.mounts" (
        lib.all (k: m.resources ? ${k}) r.mounts && lib.unique r.mounts == r.mounts
      )
    );
    assert each "resources" (p: r: require p (r.uid >= 0 && pathOK r.target));
    assert each "services" (
      p: s:
      require "${p}.run" (m.runs ? ${s.run})
      && require "${p}.port" (s.port > 0 && s.port <= 65535)
      && require "${p}.groups" ((m.settings.${s.groups}.type or null) == "stringList")
      && require p (s.reach == "home" && s.signIn == "box" && pathOK s.healthPath)
    );
    m;
in
{
  inherit read accepts;
  load = dir: read (baseNameOf dir) (builtins.readFile (dir + "/module.json"));
}
