# The names an app's file writes for a value it cannot know: `@app.url@`, in a
# variable or in a read-only file. The list is closed, and there is no
# condition, no loop and no default. The other reader of the same words is
# agent/plan/src/names.rs, which also gives each its value.
{ lib }:
let
  known = (lib.importJSON ./schema.json).version;
  # A letter first, so that `a@b.c` and `@@` stay what they are.
  all =
    text: map lib.head (lib.filter lib.isList (builtins.split "@([A-Za-z][A-Za-z0-9._-]*)@" text));
  # What a need gives, by what does it. `on` is `true` while it is met, for one
  # that may not be.
  gives =
    need: field:
    if !(need ? role) || need.role == "ingress" then
      false
    else if field == "on" then
      need.missing == "degrade"
    else
      lib.elem field (
        {
          database = [
            "url"
            "host"
            "port"
            "user"
            "password"
            "name"
          ];
          mail = [
            "host"
            "port"
            "user"
            "password"
          ];
          ai-gateway = [
            "url"
            "host"
            "port"
            "password"
          ];
          sign-in = [ ];
        }
        .${need.role} or [
          "url"
          "host"
          "port"
        ]
      );
  # The source of the secret in what a need gives, where there is one.
  secretOfNeed =
    need: field:
    if
      need.role == "database"
      && lib.elem field [
        "password"
        "url"
      ]
    then
      "database"
    else if need.role == "mail" && field == "password" then
      "mail"
    # The home knows the app by it.
    else if need.role == "ai-gateway" && field == "password" then
      "generated"
    else
      null;
  # Why this app has no such value, or, in a file, may not have it: a variable
  # is left out with its need, and a file cannot be.
  refusal =
    m: file: name:
    let
      words = lib.splitString "." name;
      word = lib.elemAt words;
      count = lib.length words;
      is =
        pattern:
        count == lib.length pattern
        && lib.all (x: x) (lib.zipListsWith (p: w: p == null || p == w) pattern words);
      page = if m.services ? web then null else "It has no page";
      address = a: if m.services ? ${a} then null else "It has no address ${a}";
      off =
        need:
        if file && need.missing == "degrade" then
          "That need can be off, and a file has only values that are always there"
        else
          null;
      signIn = lib.filter (n: n.role or null == "sign-in") (lib.attrValues m.needs);
      setting = m.settings.${word 1}.type or null;
      secret = m.secrets.${word 1} or null;
      need = m.needs.${word 1} or null;
      source = secretOfNeed need (word 2);
    in
    if
      is [
        "app"
        "url"
      ]
    then
      address "web"
    else if
      is [
        "app"
        "host"
      ]
      || is [
        "home"
        "proxy"
      ]
    then
      page
    else if
      is [
        "app"
        null
        "url"
      ]
    then
      address (word 1)
    else if
      is [
        "home"
        "timezone"
      ]
      || is [
        "home"
        "name"
      ]
    then
      null
    else if
      is [
        "home"
        "sign-in"
        "url"
      ]
    then
      if signIn == [ ] then "It has no need with the role sign-in" else off (lib.head signIn)
    else if
      is [
        "setting"
        null
      ]
    then
      if setting == null then
        "It has no setting ${word 1}"
      else if
        lib.elem setting [
          "stringList"
          "reference"
        ]
      then
        "That setting is not one value"
      else
        null
    else if
      is [
        "secret"
        null
      ]
    then
      if secret == null then
        "It has no secret ${word 1}"
      else if
        lib.elem secret.source [
          "database"
          "mail"
        ]
      then
        "That one comes with a need. Name the need's password"
      else if secret.source == "entered" && !(secret ? variable) then
        "Say which variable of its file that is"
      else if file && !(secret.required or true) then
        "That secret can be missing, and a file has only values that are always there"
      else
        null
    else if
      is [
        "need"
        null
        null
      ]
    then
      if need == null then
        "It has no need ${word 1}"
      else if !(gives need (word 2)) then
        "The need ${word 1} gives no ${word 2}"
      # Its password goes by the need's name in the plan.
      else if source != null && secret != null && secret.source != source then
        "Its secret ${word 1} is something else"
      else
        off need
    else if
      is [
        "part"
        null
        "host"
      ]
    then
      if m.runs ? ${word 1} then null else "It has no part ${word 1}"
    else
      "There is no such value";
  first = lib.findFirst (x: x != null) null;
  # Every value a name can be in. An app's assets are not here: they are other
  # files, and the resolver reads those.
  values =
    m:
    lib.concatLists (
      lib.mapAttrsToList (
        run: r:
        lib.mapAttrsToList (name: text: {
          at = "runs.${run}.environment.${name}";
          file = false;
          inherit text;
        }) r.environment
      ) m.runs
    )
    ++ lib.concatLists (
      lib.mapAttrsToList (
        name: r:
        lib.optional (r ? text) {
          at = "resources.${name}.text";
          file = true;
          inherit (r) text;
        }
      ) m.resources
    );
  elsewhere =
    path: v:
    if lib.isString v then
      if all v == [ ] then
        null
      else
        "${lib.concatStringsSep "." path} asks for ${lib.head (all v)}. Only a variable or a file can"
    else if lib.isList v then
      first (lib.imap0 (i: elsewhere (path ++ [ (toString i) ])) v)
    else if lib.isAttrs v then
      first (
        lib.mapAttrsToList (
          key: x:
          if
            lib.length path == 2
            && (
              lib.head path == "runs" && key == "environment" || lib.head path == "resources" && key == "text"
            )
          then
            null
          else
            elsewhere (path ++ [ key ]) x
        ) v
      )
    else
      null;
  refused =
    m: v:
    let
      asked = all v.text;
      why = lib.findFirst (x: x.why != null) null (
        map (name: {
          inherit name;
          why = refusal m v.file name;
        }) asked
      );
    in
    if asked == [ ] then
      null
    else if m ? native then
      "${v.at} asks for a value by its name, and this app's own code fills in its values"
    else if m.version == 1 then
      "${v.at} asks for a value by its name, and those are version 2 of the words. Say \"version\": 2"
    else if why == null then
      null
    else
      "${v.at} asks for ${why.name}. ${why.why}";
in
{
  inherit all;
  # Words of a Daedalus after this one: asked before anything else is read.
  newer =
    m:
    if lib.isInt (m.version or null) && m.version > known then
      "module.json uses version ${toString m.version} of the words, and this Daedalus knows ${toString known}. Update Daedalus first. Nothing was changed"
    else
      null;
  # The first name this app has no value for, and why; null when all is well.
  refusal =
    m:
    let
      where = elsewhere [ ] m;
    in
    if where != null then where else first (map (refused m) (values m));
  # Where the secrets come from that a run's variables and files name; `files`
  # has the texts of the app's assets.
  sources =
    m: files: run:
    let
      r = m.runs.${run};
      file = k: m.resources.${k}.text or (files.${m.resources.${k}.asset or ""} or "");
      source =
        name:
        let
          words = lib.splitString "." name;
          id = lib.elemAt words 1;
        in
        if lib.head words == "secret" then
          [ m.secrets.${id}.source ]
        else if lib.head words == "need" then
          lib.remove null [ (secretOfNeed m.needs.${id} (lib.last words)) ]
        else
          [ ];
    in
    lib.unique (
      lib.concatMap source (lib.concatMap all (lib.attrValues r.environment ++ map file r.mounts))
    );
  # The secrets of the app's own its variables and files name.
  secrets =
    m:
    lib.concatMap (
      v:
      lib.concatMap (n: lib.optional (lib.hasPrefix "secret." n) (lib.removePrefix "secret." n)) (
        all v.text
      )
    ) (values m);
}
