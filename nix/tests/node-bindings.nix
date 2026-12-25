# The nodes.json reader (platform/lib/nodes-lib.nix) and the option it feeds
# (platform/nodes.nix, `fleet.nodeBindings`): a schema 2 file's bindings are
# accepted and come back out as the file holds them, a schema 1 file still
# reads (the controller migrates it on its next write), and a binding the
# writer would never produce is refused with its alias named. Daedalus 1.0
# wave 6.6.6.
{ pkgs }:
let
  inherit (pkgs) lib;
  read = import ../platform/lib/nodes-lib.nix { inherit lib; };
  example = builtins.fromJSON (builtins.readFile ../../example-host/site/nodes.json);

  node = {
    id = "a2272f1b0bdac468";
    name = "gaming-pc";
    os = "windows";
    providers.lemonade.port = 13305;
  };
  bound = {
    chat = {
      machine = node.id;
      kind = "lemonade";
      model = "Qwen3-8B-GGUF";
      revision = 3;
    };
    stt = {
      machine = "box";
      kind = "subgen";
      model = "large-v3";
      revision = 1;
    };
    # Withdrawn, or its machine left: kept, with the revision moved on.
    tts = {
      machine = null;
      kind = "lemonade";
      model = "kokoro-v1";
      revision = 2;
    };
  };
  # What the reader fills in where the file is silent.
  full = lib.mapAttrs (
    _: b:
    {
      also = [ ];
      wake = false;
      outside = null;
    }
    // b
  );
  v2 = bindings: {
    schemaVersion = 2;
    nodes = [ node ];
    inherit bindings;
  };
  ok = doc: (read doc).errors == [ ];
  refused = bindings: (read (v2 bindings)).errors != [ ];
  home = {
    machine = "box";
    kind = "subgen";
    model = "whisper";
  };
  several.chat = bound.chat // {
    also = [ home ];
    wake = true;
    outside = "paid";
  };
  one = b: { chat = bound.chat // b; };

  # The option, evaluated alone with what nodes.nix reads beside it.
  option =
    bindings:
    (lib.evalModules {
      modules = [
        ../platform/nodes.nix
        {
          options.fleet.export.domains = lib.mkOption {
            type = lib.types.attrsOf (
              lib.types.submodule {
                options.data = lib.mkOption { type = lib.types.attrsOf lib.types.anything; };
              }
            );
            default = { };
          };
          options.fleet.webApps = lib.mkOption {
            type = lib.types.attrsOf lib.types.anything;
            default = { };
          };
          options.assertions = lib.mkOption {
            type = lib.types.listOf lib.types.anything;
            default = [ ];
          };
          config.fleet.nodeBindings = bindings;
        }
      ];
    }).config.fleet;
in
# Round trip: what the file holds is what the platform declares, and the
# declared value renders back to the same JSON.
assert ok (v2 bound);
assert (read (v2 bound)).bindings == full bound;
assert (option bound).nodeBindings == full bound;
assert
  builtins.toJSON (option bound).export.domains.nodes.data.bindings == builtins.toJSON (full bound);
# Several computers and both switches (card 11.8).
assert ok (v2 several);
assert (option (read (v2 several)).bindings).nodeBindings == several;
assert refused (one {
  also = [ (home // { machine = "0000000000000000"; }) ];
});
assert refused (one {
  also = [
    home
    home
  ];
});
assert refused (one {
  wake = "yes";
});
assert refused (one {
  outside = "";
});
assert refused {
  tts = bound.tts // {
    outside = "paid";
  };
};
# No binding, no key in the export: a generation before 6.6.6 had none.
assert !((option { }).export.domains.nodes.data ? bindings);
# The example host's file reads clean, with its binding.
assert ok example;
assert (read example).bindings.chat.machine == "a2272f1b0bdac468";
# Schema 1 still reads, with no bindings; no file reads as empty.
assert ok {
  schemaVersion = 1;
  nodes = [ node ];
};
assert
  (read {
    schemaVersion = 1;
    nodes = [ node ];
  }).bindings == { };
assert ok null;
assert (read null).nodes == [ ];
# Refused: a version this engine does not know, bindings in schema 1, schema
# 2 without them.
assert !(ok (v2 { } // { schemaVersion = 3; }));
assert
  !(ok {
    schemaVersion = 1;
    nodes = [ node ];
    bindings = { };
  });
assert
  !(ok {
    schemaVersion = 2;
    nodes = [ node ];
  });
# Refused: each way a binding can be malformed, its alias named.
assert refused (one {
  machine = "0000000000000000";
});
assert refused (one {
  revision = 0;
});
assert refused (one {
  revision = "3";
});
assert refused (one {
  kind = "Lemonade";
});
assert refused (one {
  model = "";
});
assert refused (one {
  model = "a\nb";
});
assert refused (one {
  extra = true;
});
assert refused { chat = lib.removeAttrs bound.chat [ "revision" ]; };
assert refused { "-chat" = bound.chat; };
assert refused { "Chat" = bound.chat; };
assert lib.hasInfix "bindings.\"chat\"" (
  lib.head
    (read (
      v2 (one {
        revision = 0;
      })
    )).errors
);
# A refused binding is left out of the value, the others kept.
assert
  (read (
    v2 (
      bound
      // {
        bad = bound.chat // {
          revision = 0;
        };
      }
    )
  )).bindings == full bound;
pkgs.runCommand "node-bindings" { } "touch $out"
