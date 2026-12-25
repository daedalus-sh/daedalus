{ pkgs }:
let
  inherit (pkgs) lib;
  reader = import ../lib/manifest { inherit lib; };
  names = import ../lib/manifest/names.nix { inherit lib; };
  parts = import ../lib/manifest/parts.nix { inherit lib; };
  pdf = reader.load ../modules/stirling-pdf;
  game = reader.load ../modules/factorio;
  speed = reader.load ../modules/myspeed;
  check =
    c:
    let
      spec = removeAttrs c [
        "valid"
        "invalid"
      ];
    in
    lib.all (reader.accepts spec) c.valid && !lib.any (reader.accepts spec) c.invalid;
  fails = value: !(builtins.tryEval (builtins.deepSeq value true)).success;
  reject = changes: fails (reader.read pdf.id (builtins.toJSON (pdf // changes)));
in
assert fails (
  reader.read "myspeed" (
    builtins.toJSON {
      inherit (speed)
        version
        id
        kind
        name
        icon
        ;
    }
  )
);
assert reader.unsupported [ ] pdf == [ ];
assert
  reader.unsupported [ ] game == [
    "credentials"
    "game"
  ];
assert reader.unsupported [ "game" "credentials" ] game == [ ];
assert fails (
  reader.read game.id (
    builtins.toJSON (lib.recursiveUpdate game { native.requires.unknown = "unsupported"; })
  )
);
assert reject {
  resources = pdf.resources // {
    unowned = {
      uid = 0;
      target = "/unowned";
    };
  };
};
assert reject { services.web = removeAttrs pdf.services.web [ "healthPath" ]; };
assert reject {
  services.web = pdf.services.web // {
    reach = "public";
  };
};
assert reject {
  services.web = pdf.services.web // {
    unauthenticatedGet = "/a`";
  };
};
assert import ./package.nix { inherit lib; };
assert import ./vpn-provider.nix { inherit pkgs; };
assert import ./gateway.nix { inherit lib; };
assert import ./catalog.nix { inherit lib; };
assert import ./slot-lifecycle.nix { inherit lib; };
assert import ./service-contracts.nix { inherit lib; };
assert import ./manifest-resolution.nix { inherit lib; };
assert import ./ownership.nix { inherit lib; };
assert import ./copies.nix { inherit lib; };
assert lib.all check (lib.importJSON ../lib/manifest/cases.json);
assert pdf.settings.authGroups.default == [ "admins" ] && pdf.resources.training-data.uid == 0;
# Each word refused where it makes no sense: one list, read by the agent's
# reader too (agent/plan/src/manifest.rs).
assert lib.all (
  c:
  let
    folder = builtins.elemAt c 0;
    m = reader.load (../modules + "/${folder}");
    changed = lib.updateManyAttrsByPath [
      {
        path = builtins.elemAt c 1;
        update = _: builtins.elemAt c 2;
      }
    ] m;
  in
  lib.assertMsg (fails (reader.read folder (builtins.toJSON changed))) "accepted: ${builtins.toJSON c}"
) (lib.importJSON ./manifest-refusals.json);
# A name an app has no value for, in the same words as that reader.
assert lib.all (
  c:
  let
    m = lib.updateManyAttrsByPath (map (w: {
      path = builtins.elemAt w 0;
      update = _: builtins.elemAt w 1;
    }) c."with") (reader.load (../modules + "/${c.app}"));
    newer = names.newer m;
    why = if newer != null then newer else names.refusal m;
  in
  lib.assertMsg (why == c.why) "${toString why}, not ${c.why}"
  && fails (reader.read c.app (builtins.toJSON m))
) (lib.importJSON ./name-refusals.json);
# An app of three parts, and why some cannot run together: the same words too.
assert
  (reader.load ./parts/modules/board).runs.board.dependsOn == [
    "cache"
    "database"
  ];
assert lib.all (
  c:
  let
    m = lib.updateManyAttrsByPath (map (w: {
      path = builtins.elemAt w 0;
      update = _: builtins.elemAt w 1;
    }) c."with") (lib.importJSON ./parts/modules/board/module.json);
    why = lib.findFirst (x: x != null) null [
      (names.newer m)
      (parts.refusal m)
      (names.refusal m)
    ];
  in
  lib.assertMsg (why == c.why) "${toString why}, not ${c.why}"
  && fails (reader.read "board" (builtins.toJSON m))
) (lib.importJSON ./part-refusals.json);
assert reject { unknown = true; } && reject { version = 5; } && reject { id = "other"; };
assert reject { version = 0; };
assert reject { runs = { }; } && reject { settings = { }; } && reject { components = { }; };
assert reject {
  services.web = pdf.services.web // {
    port = 0;
  };
};
# A declared read names a binding and a fixed GET path, never a URL or a method.
assert (reader.read pdf.id (builtins.toJSON pdf)).reads.status.binding == "web:stirling-pdf";
assert lib.all (r: reject { reads.status = pdf.reads.status // r; }) [
  { binding = "https://stirling.example"; }
  { binding = "host:0"; }
  { path = "/api/../admin"; }
  { path = "api/v1/info/status"; }
  { slot = "stirling key"; }
  { fields = [ ]; }
  { method = "POST"; }
  { operation = "home.tools.stirling"; }
];
assert reject { reads.status = removeAttrs pdf.reads.status [ "path" ]; };
# A page is placed by its owner; a module that joins it says nothing of its look.
assert pdf.faces.pages.tools.category == "home";
assert lib.all (p: reject { faces.pages.tools = p; }) [
  { order = 1; }
  {
    category = "home";
    join = true;
    order = 1;
  }
  {
    category = "home";
    join = true;
    probes = [ "x" ];
  }
  {
    category = "home";
    order = -1;
  }
  {
    category = "home/x";
    order = 1;
  }
  {
    category = "home";
    order = 1;
    probes = [
      "a"
      "a"
    ];
  }
  {
    category = "home";
    order = 1;
    script = "x";
  }
];
assert reject { faces.page = "home/tools"; };
# An integration: its tables and tools come with a reader, and detail says
# whose it is, by what and for how long.
assert
  let
    sample = {
      version = 1;
      id = "sample";
      kind = "feature";
      name = "Sample";
      icon = "sample.svg";
      agent = {
        capability = "sample";
        protocol = 1;
        systems = [ "linux" ];
        scope = "machine";
      };
      keeps = {
        games.key = [ "key" ];
        moves = {
          key = [
            "key"
            "first"
          ];
          detailOf = "games";
          by = "key";
          days = 90;
        };
      };
    };
    refused = changes: fails (reader.read sample.id (builtins.toJSON (sample // changes)));
    detail = sample.keeps.moves;
    keeps =
      d:
      refused {
        keeps = sample.keeps // {
          moves = d;
        };
      };
  in
  !(fails (reader.read sample.id (builtins.toJSON sample)))
  && keeps (detail // { detailOf = "nothing"; })
  && keeps (detail // { days = 0; })
  && keeps (removeAttrs detail [ "by" ])
  && keeps (detail // { key = [ ]; })
  && keeps (
    removeAttrs detail [
      "detailOf"
      "by"
      "days"
    ]
    // {
      count = "moves";
    }
  )
  && fails (reader.read sample.id (builtins.toJSON (removeAttrs sample [ "agent" ])));
# Across modules: one owner per page, and a joined page must have one.
assert
  let
    faces = import ../lib/manifest/faces.nix { inherit lib; };
    def = pages: {
      kind = "app";
      faces.pages = pages;
    };
    run =
      defs:
      faces {
        definitions = defs;
        enabled = id: id != "off";
      };
    ok = run {
      a = def {
        t.category = "c";
        t.order = 10;
      };
      off = def {
        t = {
          category = "c";
          join = true;
        };
      };
      none.kind = "app";
    };
  in
  ok.errors == [ ]
  &&
    lib.attrNames ok.data.modules == [
      "a"
      "off"
    ]
  && !ok.data.modules.off.enabled
  && ok.data.modules.a.enabled
  &&
    (run {
      b = def {
        t = {
          category = "c";
          join = true;
        };
      };
    }).errors != [ ]
  &&
    (run {
      a = def {
        t.category = "c";
        t.order = 1;
      };
      b = def {
        t.category = "c";
        t.order = 2;
      };
    }).errors != [ ];
# A declaration selects a reviewed view, and an action a fixed verb by name;
# neither carries code, a unit or an argument.
assert lib.all (p: reject { faces.pages.tools = p; }) [
  {
    category = "home";
    order = 1;
    view = "custom";
  }
  {
    category = "home";
    order = 1;
    view = "../x";
  }
];
assert lib.all (a: reject { actions.restart = a; }) [
  { label = "Restart"; }
  {
    label = "Restart";
    verb = "x";
  }
  {
    label = "Restart";
    verb = "x y";
    confirm = "Ends it.";
  }
  {
    label = "Restart";
    verb = "x";
    confirm = "Ends it.";
    unit = "x.service";
  }
];
assert
  (reader.read pdf.id (
    builtins.toJSON (
      pdf
      // {
        actions.restart = {
          label = "Restart";
          verb = "stirling-restart";
          confirm = "Ends every open job.";
        };
      }
    )
  )).actions.restart.verb == "stirling-restart";
# A generic page carries its subject from provenance, its probes defaulting
# to the module's own webApps; an action resolves only to a parameterless
# verb its own module contributes, and only where that module is on.
assert
  let
    faces = import ../lib/manifest/faces.nix { inherit lib; };
    verb =
      owners: extra:
      {
        unit = "a-restart.service";
        timeoutSec = 60;
        selectors = { };
        patterns = { };
        inherit owners;
      }
      // extra;
    run =
      verbs: actions: on:
      faces {
        definitions.a = {
          kind = "app";
          name = "A";
          icon = "a.svg";
          settings.groups = {
            type = "stringList";
            label = "Groups";
          };
          settings.root = {
            type = "path";
            label = "Root";
          };
          faces.pages.t = {
            category = "c";
            order = 10;
            view = "generic";
          };
          inherit actions;
        };
        enabled = _: on;
        inventory.a = {
          runs.a-server = { };
          services = [
            "a"
            "gone"
          ];
          unitContributions = [
            "podman-a-server"
            "a-render"
          ];
        };
        webApps.a = {
          hostname = "a.example.org";
          healthPath = "/health";
        };
        settingOf =
          _: n:
          {
            groups = [ "admins" ];
            root = "/srv/a";
          }
          .${n};
        inherit verbs;
      };
    restart.restart = {
      label = "Restart";
      verb = "a-restart";
      confirm = "Ends it.";
    };
    good = run { a-restart = verb [ "a" ] { }; } restart true;
    page = good.data.modules.a.pages.t;
  in
  good.errors == [ ]
  && page.probes == [ "a" ]
  && page.subject.runs == [ "a-server" ]
  &&
    page.subject.services == [
      {
        name = "a";
        host = "a";
        healthPath = "/health";
      }
    ]
  && page.subject.units == [ "a-render" ]
  && page.subject.settings.groups.value == [ "admins" ]
  && page.subject.settings.root.value == null
  && good.data.modules.a.actions.restart.unit == "a-restart.service"
  && (run { } restart true).errors != [ ]
  && (run { a-restart = verb [ "b" ] { }; } restart true).errors != [ ]
  && (run { a-restart = verb [ "a" "b" ] { }; } restart true).errors != [ ]
  && (run { a-restart = verb [ "a" ] { selectors.x = [ "1" ]; }; } restart true).errors != [ ]
  && (run { a-restart = verb [ "a" ] { unit = "a@{x}.service"; }; } restart true).errors != [ ]
  && (run { } restart false).errors == [ ]
  && !((run { } restart false).data.modules.a ? actions);
# Roles, their providers and dependents (6.6.4): a dependent that is on and
# blocks makes the role required; one that is off does not; a module needed
# by name counts as a dependent too; an account lists what uses it.
assert
  let
    infra = import ../lib/manifest/infrastructure.nix { inherit lib; };
    out =
      on:
      (infra {
        definitions = {
          idp = {
            name = "IdP";
            provides.sign-in = { };
          };
          app = {
            kind = "app";
            provides.films = { };
            needs.login = {
              role = "sign-in";
              version = 1;
              missing = "block";
              reason = "No local login.";
            };
          };
          mcp = {
            needs.app = {
              module = "app";
              version = 1;
              missing = "degrade";
              reason = "Reads the app.";
            };
            needs.films = {
              role = "films";
              version = 1;
              missing = "degrade";
              reason = "Reads the films.";
            };
          };
        };
        enabled = id: id != "app" || on;
        inventory.idp = {
          runs.idp = { };
          unitContributions = [
            "podman-idp"
            "idp-clients"
          ];
        };
        accounts.dns = {
          label = "DNS";
          settings = null;
          users = [
            "b"
            "a"
            "b"
          ];
        };
      }).data;
    live = out true;
  in
  live.roles.sign-in.provider == "idp"
  && live.roles.sign-in.required
  &&
    live.roles.sign-in.consumers == [
      {
        module = "app";
        need = "login";
        enabled = true;
        missing = "block";
        reason = "No local login.";
        via = "sign-in";
      }
    ]
  &&
    live.modules.idp.impact == {
      runs = [ "idp" ];
      units = [ "idp-clients" ];
    }
  # What apps do for each other is no job of the server's.
  && lib.attrNames live.roles == [ "sign-in" ]
  &&
    map (d: d.module) live.modules.app.dependents == [
      "mcp"
      "mcp"
    ]
  && !live.modules.app.required
  && !(out false).roles.sign-in.required
  &&
    live.accounts.dns.users == [
      "a"
      "b"
    ];
# Setup steps (6.6.6): an ordered list of records, a link only of its own
# or on one of the module's services, done by its vault file or a check.
assert (builtins.elemAt speed.setup 0).id == "schedule";
assert reject {
  setup = [ { id = "a"; } ];
};
assert reject {
  setup = [
    {
      id = "a";
      text = "Do it.";
    }
  ];
};
assert reject {
  setup = [
    {
      id = "a";
      text = "Open it.";
      url = "http://example.com/";
      verify = "It opens.";
    }
  ];
};
assert reject {
  setup = [
    {
      id = "a";
      text = "Paste it.";
      slot = "../env.sops";
    }
  ];
};
assert reject {
  setup = {
    a.text = "Not a list.";
  };
};
# The catalog (6.6.6): apps, connectors and packages, on or off; a need met
# by a running provider; a vault slot provided or missing, never its value;
# a service link only while the module runs; what removal keeps.
assert
  let
    view = import ../lib/manifest/catalog-view.nix { inherit lib; };
    step = {
      id = "key";
      text = "Create a key.";
      slot = "env.sops";
    };
    out =
      on: has:
      (view {
        definitions = {
          gw = {
            name = "Gateway";
            icon = "gw";
            kind = "infrastructure";
            provides.ai-gateway = { };
          };
          tracker = {
            name = "Tracker";
            icon = "tracker";
            kind = "feature";
            form = "connector";
            needs.gateway = {
              role = "ai-gateway";
              version = 1;
              missing = "block";
              reason = "Served through the gateway.";
            };
            setup = [ step ];
          };
          web = {
            name = "Web";
            icon = "web";
            kind = "app";
            setup = [
              {
                id = "open";
                text = "Open it.";
                service = "web";
                path = "/settings";
                values.minute = "7";
                verify = "It says 7.";
              }
            ];
          };
          plumbing = {
            name = "Plumbing";
            icon = "p";
            kind = "feature";
          };
        };
        enabled = id: id != "web" || on;
        webApps.web.hostname = "web.example.org";
        vaultHas = id: slot: has && id == "tracker" && slot == "env.sops";
        inventory.web = {
          runs.web = { };
          state = [ "web" ];
          databases = [ "web" ];
          secretSlots = [ ];
          unitContributions = [ "podman-web" ];
        };
      }).data.entries;
    live = out true true;
    off = out false false;
  in
  lib.attrNames live == [
    "tracker"
    "web"
  ]
  && live.tracker.form == "connector"
  &&
    live.tracker.needs == [
      {
        need = "gateway";
        kind = "role";
        target = "ai-gateway";
        by = "gw";
        candidates = [ "gw" ];
        missing = "block";
        reason = "Served through the gateway.";
        met = true;
      }
    ]
  && (builtins.head live.tracker.setup).state == "provided"
  && (builtins.head off.tracker.setup).state == "missing"
  && (builtins.head live.web.setup).url == "https://web.example.org/settings"
  && (builtins.head off.web.setup).url == null
  && (builtins.head off.web.setup).state == "manual"
  && (builtins.head live.web.setup).values == { minute = "7"; }
  && !off.web.enabled
  &&
    live.web.retained == {
      state = [ "web" ];
      databases = [ "web" ];
      slots = [ ];
    }
  &&
    live.web.impact == {
      runs = [ "web" ];
      units = [ ];
    };
pkgs.runCommand "manifest-contract" { } "touch $out"
