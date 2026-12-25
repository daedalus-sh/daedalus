{ lib }:
let
  schema = lib.importJSON ./schema.json;
  fail = path: message: throw "module.json ${path}: ${message}";
  require = path: ok: if ok then true else fail path "invalid value";
  id = v: builtins.isString v && builtins.match "[a-zA-Z0-9][a-zA-Z0-9_-]*" v != null;
  pathOK =
    v: builtins.isString v && lib.hasPrefix "/" v && !(builtins.elem ".." (lib.splitString "/" v));
  subnetOK = v: builtins.match "10(\\.[0-9]{1,3}){2}\\.0/24" v != null;
  variableOK = v: builtins.match "[A-Z][A-Z0-9_]*" v != null;
  # A file of the module's own folder.
  fileOK =
    v:
    lib.all (
      x:
      !(builtins.elem x [
        ""
        "."
        ".."
      ])
    ) (lib.splitString "/" v);
  inherit (import ./folders.nix { inherit lib; }) folderName ownName;
  names = import ./names.nix { inherit lib; };
  parts = import ./parts.nix { inherit lib; };
  says = folder: why: if why == null then true else throw "${folder}: ${why}";
  headerOK = v: builtins.match "[A-Za-z][A-Za-z0-9-]*" v != null;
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
    else if lib.hasPrefix "list:" kind then
      # An ordered list of records, each checked as its kind at its index.
      require path (builtins.isList v)
      && lib.all (
        i: validate "${path}.${toString i}" (lib.removePrefix "list:" kind) (builtins.elemAt v i)
      ) (lib.range 0 (builtins.length v - 1))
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
      hasRole = need: m.needs ? ${need} && m.needs.${need} ? role;
      needsRole = role: lib.any (n: (n.role or null) == role) (lib.attrValues m.needs);
      each =
        field: f: lib.all (k: f "root.${field}.${k}" m.${field}.${k}) (builtins.attrNames m.${field});
    in
    assert says folder (names.newer raw);
    assert validate "root" "manifest" raw;
    assert says folder (
      if m.private && m.version < 4 then
        "private is version 4 of the words. Say \"version\": 4"
      else
        null
    );
    assert says folder (parts.refusal m);
    assert require "root.version" (m.version > 0);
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
    # What it does for others: which of its runs answers, where, and the GET
    # that says it is ready. Infrastructure does not list its runs.
    assert each "provides" (
      p: o:
      require p (
        (if o ? run then m.runs == { } || m.runs ? ${o.run} else !(o ? port))
        && (if o ? port then o.port > 0 && o.port <= 65535 else !(o ? path))
        && (!(o ? path) || pathOK o.path)
      )
    );
    assert each "runs" (
      p: r:
      require "${p}.component" (m.components ? ${r.component})
      && require "${p}.mounts" (
        lib.all (k: m.resources ? ${k}) r.mounts && lib.unique r.mounts == r.mounts
      )
      # In order: a later file wins.
      && require "${p}.secrets" (
        lib.all (k: m.secrets ? ${k}) (r.secrets or [ ])
        && lib.unique (r.secrets or [ ]) == (r.secrets or [ ])
      )
      # `waitsForSignIn`: it reads the box's sign-in once, at its start.
      # The need whose provider must answer first. Another app is said only by
      # a need, never by its container.
      && require "${p}.waitsFor" (!(r ? waitsFor) || hasRole r.waitsFor)
      && require "${p}.dependsOn" (lib.all (d: m.runs ? ${d} || hasRole d) (r.dependsOn or [ ]))
      && require "${p}.limits" (
        !(r ? limits)
        ||
          r.limits != { }
          && lib.all (v: v > 0) (lib.attrValues r.limits)
          && (!(r.limits ? swapMb) || r.limits ? memoryMb)
      )
    );
    # `entered`: the operator's sealed file. `generated`: made on the box,
    # once. `database`: the app's own, on the shared cluster. `mail`: the
    # box's relay password. The last three are never entered anywhere.
    # One is handed whole to a container, or named where a value is.
    assert each "secrets" (
      p: s:
      let
        name = lib.removePrefix "root.secrets." p;
        handed = lib.any (r: builtins.elem name (r.secrets or [ ])) (lib.attrValues m.runs);
        byName = m.version > 1;
      in
      require p (
        builtins.elem s.source [
          "entered"
          "generated"
          "database"
          "mail"
        ]
        && (
          if
            builtins.elem s.source [
              "generated"
              "mail"
            ]
          then
            s ? variable || !handed && byName
          else
            # The line of the file that is meant, where it is named.
            !(s ? variable) || s.source == "entered" && byName
        )
        && (!(s ? variable) || variableOK s.variable)
        && (!(s ? required || s ? restarts) || s.source == "entered")
        # An asset can name one too; the resolver has its text.
        && (
          handed
          || builtins.elem name (names.secrets m)
          || byName && lib.any (r: r ? asset) (lib.attrValues m.resources)
        )
        # What another gives it is a need, with what happens without.
        && (
          !(builtins.elem s.source [
            "database"
            "mail"
          ])
          || needsRole s.source
        )
      )
    );
    assert each "dashboards" (p: d: require p (fileOK d.file && !lib.hasInfix "/" d.folder));
    assert each "resources" (
      p: r:
      let
        key = lib.removePrefix "root.resources." p;
        none = lib.all (k: !(r ? ${k}));
      in
      require p (
        lib.count (k: r ? ${k}) [
          "kind"
          "native"
          "text"
          "asset"
          "repository"
        ] == 1
        # A folder: what it holds, its name, and whose it is.
        && (
          if r ? kind then
            builtins.elem r.kind [
              "state"
              "library"
              "cache"
            ]
            && fileOK (folderName key r)
            && !lib.hasInfix ":" (folderName key r)
            # The app's own, unless it names another that lends it.
            && (if r ? owner then !(r ? uid) && r.owner != m.id else r ? uid || m ? native)
            # One folder is one kind and one owner's, however often it is named.
            && lib.all (
              k:
              let
                o = m.resources.${k};
              in
              !(o ? kind && ownName (folderName k o) == ownName (folderName key r))
              || o.kind == r.kind && (o.owner or null) == (r.owner or null)
            ) (lib.attrNames m.resources)
          else
            none [
              "uid"
              "owner"
              "folder"
            ]
        )
        # A file of the app's own is read-only: these words.
        && (r ? kind || r ? native || !(r ? mode))
        && (r.uid or 0) >= 0
        && (r.gid or 0) >= 0
        && (!(r ? gid) || r ? uid)
        && builtins.elem (r.mode or "rw") [
          "ro"
          "rw"
        ]
        && builtins.elem (r.native or "host") [
          "generated"
          "runtime"
          "host"
        ]
        # Without a target it is a folder made ready and not mounted itself.
        && (if r ? target then pathOK r.target && !lib.hasInfix ":" r.target else r ? uid)
        && (!(r ? asset) || fileOK r.asset)
        # One file of a public repository, at the commit `option` names.
        && (r ? repository) == (r ? path)
        && (r ? repository) == (r ? option)
        && (
          !(r ? repository)
          || builtins.match "[A-Za-z0-9._-]+/[A-Za-z0-9._-]+" r.repository != null && fileOK r.path
        )
      )
    );
    assert require "root.workload" (
      m.kind != "app"
      || (
        (m.runs != { } || (m.native.units or [ ]) != [ ])
        && lib.all (
          k: m.resources.${k} ? target == lib.any (r: builtins.elem k r.mounts) (lib.attrValues m.runs)
        ) (lib.attrNames m.resources)
        && lib.all (k: lib.any (r: r.component == k) (lib.attrValues m.runs)) (lib.attrNames m.components)
      )
    );
    assert each "components" (
      p: c:
      require p ((c ? pin) != (c ? build) && (m ? native || (c ? repository && c ? project && c ? pin)))
    );
    assert require "root.scrape" (
      !(m ? scrape)
      || (
        # On the web service, or on a port of its own that nothing else reaches.
        (
          if m.scrape ? port then
            m.runs ? ${m.scrape.run or ""} && m.scrape.port > 0 && m.scrape.port <= 65535
          else
            !(m.scrape ? run) && m.services ? web
        )
        && pathOK (m.scrape.path or "/")
        && builtins.match "[1-9][0-9]*s" (m.scrape.interval or "1s") != null
      )
    );
    assert require "root.native" (
      !(m ? native)
      || (
        m.native.requires != { }
        && lib.all (k: builtins.elem k schema.effects) (lib.attrNames m.native.requires)
        && (m.native.databases == [ ] || needsRole "database")
        && lib.all (
          r:
          (m.runs ? ${r.run} || builtins.elem r.run m.native.units)
          && builtins.elem r.reach [
            "home"
            "tunnel"
          ]
          && builtins.elem r.auth [
            "oidc"
            "none"
          ]
          && (!(r ? port) || (r.port > 0 && r.port <= 65535))
          && (r.probe == "default" || pathOK r.probe)
        ) (lib.attrValues m.native.routes)
        && lib.all (
          k:
          m.runs ? ${k}
          && hasRole m.native.listeners.${k}.exit
          && (m.native.listeners.${k}.probe == "default" || pathOK m.native.listeners.${k}.probe)
        ) (lib.attrNames m.native.listeners)
      )
    );
    # A service read the module declares. Only its shape is checked here: the
    # operation, GET path, inputs, fields and adapter must also match a read
    # the reader registers (agent/queries/src/service/registry.rs), and the
    # binding resolves through the host's publishing export, never a URL.
    assert each "reads" (
      p: r:
      require "${p}.operation" (
        builtins.match "[a-z][a-z0-9-]*(\\.[a-z0-9-]+)*\\.v[1-9][0-9]*" r.operation != null
      )
      && require "${p}.binding" (
        r.binding == "gateway"
        || builtins.match "(web|service|tunnel):[a-z0-9-]+" r.binding != null
        || builtins.match "host:[1-9][0-9]{0,4}" r.binding != null
      )
      && require "${p}.path" (
        lib.hasPrefix "/" r.path
        && !lib.hasInfix ".." r.path
        && !lib.hasInfix "//" r.path
        && builtins.match ".*[[:space:]#].*" r.path == null
      )
      && require "${p}.slot" (
        !(r ? slot) || builtins.match "[A-Z][A-Z0-9_]*(:[A-Z][A-Z0-9_]*)?" r.slot != null
      )
      && require "${p}.inputs" (
        lib.unique (r.inputs or [ ]) == (r.inputs or [ ])
        && lib.all (i: builtins.match "[a-zA-Z][a-zA-Z0-9]*" i != null) (r.inputs or [ ])
      )
      && require "${p}.fields" (r.fields != [ ] && lib.unique r.fields == r.fields)
    );
    assert each "services" (
      p: s:
      require "${p}.run" (m.runs ? ${s.run})
      && require "${p}.port" (s.port > 0 && s.port <= 65535)
      # `box`: the platform's gate, with who may pass. `own`: the app signs in.
      && require "${p}.groups" (
        if s.signIn == "box" then
          s ? description && (m.settings.${s.groups or ""}.type or null) == "stringList"
        else
          !(
            s ? groups
            || s ? description
            || s ? unauthenticatedGet
            || s ? allowPublic
            || s ? open
            || s ? signedInAs
          )
      )
      && require "${p}.subnet" (!(s ? subnet) || (s.isolated or false) && subnetOK s.subnet)
      && require p (
        !(s ? unauthenticatedGet) || builtins.match "/[A-Za-z0-9_-]+" s.unauthenticatedGet != null
      )
      # What passes the gate without a sign-in: the app checks these itself.
      && require "${p}.open" (
        !(s ? open)
        || (
          s.open != { }
          && !(s ? unauthenticatedGet)
          && lib.all (v: builtins.match "/[A-Za-z0-9._/-]+" v != null) (
            (s.open.prefixes or [ ]) ++ (s.open.paths or [ ])
          )
          && lib.all headerOK (s.open.headers or [ ])
        )
      )
      # The header that tells the app who passed. Only the proxy may reach it.
      && require "${p}.signedInAs" (
        !(s ? signedInAs)
        || (
          (s.isolated or false)
          && headerOK s.signedInAs.header
          # One account for everybody, always the same or the site's choice;
          # or what the sign-in says of the person.
          &&
            lib.count (k: s.signedInAs ? ${k}) [
              "user"
              "setting"
              "claim"
            ] == 1
          && s.signedInAs.claim or "email" == "email"
          && (!(s.signedInAs ? setting) || (m.settings.${s.signedInAs.setting}.type or null) == "string")
        )
      )
      # The first label of its address, where that is not the app's own ID.
      && require "${p}.host" (
        !(s ? host) || builtins.match "[a-z0-9]([a-z0-9-]*[a-z0-9])?" s.host != null
      )
      # The probe signs in with a key the prober holds: without one, an app
      # that answers 401 looks healthy whatever is behind it.
      && require "${p}.healthKey" (
        !(s ? healthKey) || headerOK s.healthKey.header && variableOK s.healthKey.variable
      )
      && require "${p}.remote" (!(s ? remote) || (m.settings.${s.remote}.type or null) == "boolean")
      && require p (
        s.reach == "home"
        && builtins.elem s.signIn [
          "box"
          "own"
        ]
        && pathOK s.healthPath
      )
    );
    # What the control plane may GET from the app, with whose key, and the
    # fields that cross. The reader checks each word again before it starts
    # (stacks/daedalus/modules-reader.nix).
    assert require "root.calls" (
      !(m ? calls)
      || lib.all (
        c:
        m.calls.services ? ${c.service}
        && lib.hasPrefix "/" c.path
        && c.fields != [ ]
        && lib.all (lib.hasPrefix "/") c.fields
      ) (lib.attrValues m.calls.calls)
    );
    # The app's own clients at the box's sign-in. Paths on its web service.
    assert each "clients" (
      p: c:
      require p (
        m.services ? web
        && c.callbacks != [ ]
        && lib.all pathOK (c.callbacks ++ (c.logout or [ ]) ++ lib.optional (c ? launch) c.launch)
        && (!(c ? groups) || (m.settings.${c.groups}.type or null) == "stringList")
        # The run that signs in with it, and the variables it reads.
        && (
          !(c ? credentials)
          ||
            m.runs ? ${c.credentials.run}
            && lib.all variableOK (lib.attrValues (removeAttrs c.credentials [ "run" ]))
        )
      )
    );
    # Setup the operator does by hand, in order (wave 6.6.6): each step says
    # what to do, where (an https link, or a path on one of the module's own
    # services, resolved to its host at export), the plain values to enter,
    # and how it is known done: the vault file it returns (`slot`, under the
    # module's own vault folder) or, outside the box's sight, how to verify
    # it (`verify`). Never a secret value, a script or markup.
    assert lib.all (
      i:
      let
        s = builtins.elemAt m.setup i;
        at = "root.setup.${toString i}";
      in
      require "${at}.id" (lib.count (o: o.id == s.id) m.setup == 1)
      && require "${at}.text" (builtins.match "[^<>]{1,400}" s.text != null)
      && require "${at}.url" (
        !(s ? url) || (!(s ? service) && builtins.match "https://[^[:space:]<>\"]+" s.url != null)
      )
      && require "${at}.service" (!(s ? service) || m.services ? ${s.service})
      && require "${at}.path" (!(s ? path) || (s ? service && pathOK s.path && !lib.hasInfix "//" s.path))
      && require "${at}.slot" (
        !(s ? slot) || builtins.match "[a-zA-Z0-9][a-zA-Z0-9._-]*\\.sops" s.slot != null
      )
      && require "${at}.verify" (
        (s ? slot || s ? verify) && (!(s ? verify) || builtins.match "[^<>]{1,400}" s.verify != null)
      )
    ) (lib.range 0 (builtins.length m.setup - 1));
    # What an integration keeps on the box, by table: its rows' key, and for a
    # table of detail whose it is, by which field, for how many days, and the
    # field of the owner that counts it. Its tools (`/mcp/<id>`) and its
    # tables come with a reader on a machine.
    assert require "root.tools" (!(m ? tools) || m ? agent);
    assert require "root.keeps" (m.keeps == { } || m ? agent);
    assert each "keeps" (
      p: k:
      require "${p}.key" (k.key != [ ])
      && require p ((k ? detailOf) == (k ? by) && (k ? detailOf) == (k ? days))
      && require "${p}.count" (!(k ? count) || k ? detailOf)
      && require "${p}.detailOf" (!(k ? detailOf) || m.keeps ? ${k.detailOf})
      && require "${p}.days" ((k.days or 1) > 0)
    );
    # A page the module fronts: `<category>/<key>` in the control plane's
    # rail. Its owner places it (order) and names what dots it (probes); a
    # module that only shares it joins, and says nothing about its look. The
    # view a page opens is the UI's own reviewed code, selected by the page
    # id (or `view`), never carried here.
    assert lib.all (
      k:
      let
        p = m.faces.pages.${k};
        at = "root.faces.pages.${k}";
      in
      if p.join or false then
        require at (!(p ? order) && !(p ? probes) && !(p ? view) && !(p ? label) && !(p ? divider))
      else
        require "${at}.order" ((p.order or (-1)) >= 0)
        && require "${at}.probes" (lib.unique (p.probes or [ ]) == (p.probes or [ ]))
        # A declaration selects one of the views the release reviewed
        # (`schema.views`); it never carries code or a path to some.
        && require "${at}.view" (!(p ? view) || builtins.elem p.view schema.views)
        # A page its module draws (`page/<category>.<key>.page.tsx`) names its
        # tab: plain text, beside the module's own mark. A generic page's name
        # is its subject's.
        && require "${at}.label" (
          !(p ? label) || (!(p ? view) && builtins.match "[^<>]{1,40}" p.label != null)
        )
    ) (lib.attrNames (m.faces.pages or { }));
    assert says folder (names.refusal m);
    m;
in
{
  inherit read accepts;
  # Missing effects block planning before rendering or publication.
  unsupported = supported: m: lib.subtractLists supported (lib.attrNames (m.native.requires or { }));
  load = dir: read (baseNameOf dir) (builtins.readFile (dir + "/module.json"));
}
