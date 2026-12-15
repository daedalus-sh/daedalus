{ lib }:
let
  plan = import ../lib/manifest/resources.nix { inherit lib; };
  input = {
    slots.auth = {
      owner = "login";
      source = "entered";
      readers = [
        "web"
        "sync"
      ];
      required = true;
      delivery = "file";
    };
    observations = { };
  };
  check =
    source: observed:
    (plan {
      slots.auth = input.slots.auth // {
        inherit source;
      };
      observations.auth = observed;
    }).slots.auth.action;
  reclaim =
    owner: explicit:
    plan (
      input
      // {
        retained.data = "db";
        resources.data = {
          inherit owner;
          reclaim = explicit;
        };
      }
    );
  partial = {
    rotating = true;
    present = true;
    producerReady = true;
    verified = [ "web" ];
  };
  ready = partial // {
    verified = [
      "web"
      "sync"
    ];
  };
in
assert
  (plan input).withheld == [
    "web"
    "sync"
  ];
assert
  (plan (
    input
    // {
      slots.auth = input.slots.auth // {
        required = false;
      };
    }
  )).withheld == [ ];
assert check "generated" { } == "generateOnce";
assert check "generated" { present = true; } == "ready";
assert check "generated" { provisioned = true; } == "recover";
assert check "produced" { } == "waitForProducer";
assert check "produced" { present = true; } == "ready";
assert check "entered" partial == "keepPrevious";
assert check "entered" (ready // { producerReady = false; }) == "keepPrevious";
assert check "entered" ready == "finishRotation";
assert !(builtins.tryEval (reclaim "db" false)).success;
assert !(builtins.tryEval (reclaim "new" true)).success;
assert (reclaim "db" true).resources.data.retention == "retain";
true
