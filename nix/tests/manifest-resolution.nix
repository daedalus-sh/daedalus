{ lib }:
let
  reader = import ../lib/manifest { inherit lib; };
  resolve = import ../lib/manifest/resolve.nix { inherit lib; };
  make =
    id: fields:
    reader.read id (
      builtins.toJSON (
        {
          version = 1;
          inherit id;
          name = id;
          kind = "feature";
          icon = "icon.svg";
        }
        // fields
      )
    );
  select = id: {
    inherit id;
    module = id;
    enabled = true;
    node = "server";
  };
  need = module: {
    inherit module;
    version = 1;
    missing = "block";
    reason = "required";
  };
  attempt =
    delta:
    resolve (
      {
        revision = "abc";
        selected = [ ];
        definitions = [ ];
      }
      // delta
    );
  fails = opts: !(builtins.tryEval (builtins.deepSeq (attempt opts) true)).success;
  pdf = reader.load ../modules/stirling-pdf;
  login = make "pocket-id" {
    kind = "infrastructure";
    provides.sign-in = { };
  };
  ingress = make "proxy" {
    kind = "infrastructure";
    provides.ingress = { };
  };
  second = make "second" { needs.login = pdf.needs.login; };
  requirements = [
    "sign-in"
    "mounts"
    "isolation"
  ];
  http = {
    definitions = [
      pdf
      login
      ingress
      second
    ];
    roles = {
      sign-in = login.id;
      ingress = ingress.id;
    };
    selected = [
      (select login.id)
      (select ingress.id)
      (select second.id)
      ((select pdf.id) // { requires = requirements; })
    ];
    available.server = requirements;
  };
  a = make "a" { needs.b = need "b"; };
  b = make "b" { needs.a = need "a"; };
  connector = make "connector" { needs.source = need "shelf"; };
  shelf = make "shelf" {
    needs.downloads = (need "downloads") // {
      missing = "degrade";
    };
  };
  books = {
    definitions = [
      connector
      shelf
    ];
    selected = map select [
      "connector"
      "shelf"
    ];
  };
  exits = make "vpn" {
    kind = "infrastructure";
    multiple = true;
  };
  owner = id: (select id) // { module = exits.id; };
  feature = make "sample" {
    kind = "feature";
    agent = {
      capability = "game";
      protocol = 1;
      systems = [ "windows" ];
      scope = "machine";
    };
  };
  media = make "media" {
    form = "package";
    parts = [
      "tv"
      "downloads"
    ];
  };
  core = make "control" { kind = "core"; };
  model = make "client" {
    needs.chat = {
      capability = "personal-chat";
      version = 1;
      missing = "block";
      reason = "choose an approved offer";
    };
  };
  local = {
    definitions = [ model ];
    selected = [ (select "client") ];
    offers.personal-chat = {
      allowed = true;
      machine = "pc";
    };
  };
in
assert fails {
  definitions = [
    (make "client" { needs.data = need "storage"; })
    (make "unrelated" { })
  ];
  selected = [
    (select "client")
    ((select "storage") // { module = "unrelated"; })
  ];
};
assert fails {
  definitions = [
    a
    a
  ];
};
assert fails {
  definitions = [ a ];
  selected = [ (select "a") ];
};
assert fails {
  definitions = [
    a
    b
  ];
  selected = map select [
    "a"
    "b"
  ];
};
assert
  (attempt { selected = [ ((select "gone") // { enabled = false; }) ]; }).inactive == [ "gone" ];
assert (attempt http).facts.stirling-pdf.deps.login.target == login.id;
assert lib.all (
  missing: fails (http // { available.server = lib.remove missing requirements; })
) requirements;
assert fails (http // { roles = removeAttrs http.roles [ "sign-in" ]; });
assert
  (attempt (http // { selected = lib.take 3 http.selected; })).facts.second.required
  == [ "pocket-id" ];
# A role the platform does itself has no module behind it.
assert
  let
    mailer = {
      definitions = [
        (make "mailer" {
          needs.mail = {
            role = "mail";
            version = 1;
            missing = "block";
            reason = "It sends letters.";
          };
        })
      ];
      selected = [ (select "mailer") ];
    };
  in
  fails mailer
  &&
    (attempt (mailer // { given = [ "mail" ]; })).facts.mailer.deps.mail == {
      target = null;
      status = "selected";
    };
assert (attempt books).facts.shelf.deps.downloads.status == "unavailable";
assert fails (books // { selected = [ (select "connector") ]; });
assert (attempt (books // { selected = [ (select "shelf") ]; })).facts ? shelf;
assert
  builtins.attrNames
    (attempt {
      definitions = [ exits ];
      selected = map owner [
        "first"
        "second"
      ];
    }).facts == [
    "first"
    "second"
  ];
assert fails {
  definitions = [ exits ];
  selected = map owner [
    "first"
    "first"
  ];
};
assert fails (local // { offers = { }; });
assert (attempt local).facts.client.deps.chat.status == "selected";
assert builtins.deepSeq [ feature media core ] true;
true
