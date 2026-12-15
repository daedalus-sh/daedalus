# Pure readiness projection. Inputs are observations and references only.
{ lib }:
{
  slots,
  observations,
  retained ? { },
  resources ? { },
}:
let
  checkResource =
    name: r:
    if retained ? ${name} && (retained.${name} != r.owner || !(r.reclaim or false)) then
      throw "resource ${name}: retained data needs explicit reclaim by its owner"
    else
      {
        inherit (r) owner;
        retention = "retain";
      };
  slot =
    name: s:
    let
      state = observations.${name} or { };
      present = state.present or false;
      history = state.provisioned or false;
      pending = state.rotating or false;
      verified = lib.all (reader: builtins.elem reader (state.verified or [ ])) s.readers;
      action =
        if
          !(builtins.elem s.source [
            "entered"
            "generated"
            "produced"
          ])
        then
          throw "${name}: unknown source"
        else if pending then
          (if present && verified && (state.producerReady or false) then "finishRotation" else "keepPrevious")
        else if present then
          "ready"
        else if history then
          "recover"
        else if s.source == "generated" then
          "generateOnce"
        else if s.source == "produced" then
          "waitForProducer"
        else
          "requestInput";
    in
    {
      inherit (s) owner readers delivery;
      inherit action;
      blocks = if s.required && !present then s.readers else [ ];
    };
  checked = lib.mapAttrs slot slots;
  claims = lib.mapAttrs checkResource resources;
in
builtins.deepSeq claims (
  builtins.deepSeq checked {
    slots = checked;
    resources = claims;
    withheld = lib.unique (lib.concatMap (s: s.blocks) (lib.attrValues checked));
  }
)
