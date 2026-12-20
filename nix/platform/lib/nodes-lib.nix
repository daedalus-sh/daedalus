# site/nodes.json read the way platform/site.nix reads it (and
# nix/tests/node-bindings.nix tests it): a decoded document, or null for no
# file, into what the platform declares — `fleet.nodes` and, since schema 2
# (Daedalus 1.0 wave 6.6.6), `fleet.nodeBindings` — and the reasons the
# document is refused, for site.nix's assertions.
#
# Schema 1: the machines. Schema 2: the same, plus `bindings`, by model alias
# → the machine that serves it (an enrolled node's id, "box" for this box's
# own provider, or null: withdrawn, or its machine left), the provider kind,
# the model and the revision a reassignment names (specs/1-site-files.md,
# "Bindings by alias → machine, kind, model, revision"). The controller's
# nodes-file writer is the only writer; it migrates a schema 1 file on its
# next write (agent controller-core `render::nodes`, whose checks these
# mirror).
#
# Fields are picked by name, so a key the control plane adds later cannot
# fail the submodule's type check before this reader learns it.
{ lib }:
doc:
let
  versions = [
    1
    2
  ];
  version = if doc == null then 2 else doc.schemaVersion or null;
  nodes = map (n: {
    inherit (n)
      id
      name
      os
      ;
    providers = lib.mapAttrs (_: p: { inherit (p) port; }) (n.providers or { });
  }) (if doc == null then [ ] else doc.nodes);
  raw = if doc == null then { } else doc.bindings or { };
  ids = map (n: n.id) nodes;

  # The gateway's alias rule (controller `decisions::model_policies`).
  isAlias = s: builtins.match "[a-z0-9][a-z0-9._-]{0,62}" s != null;
  isLabel = s: builtins.match "[a-z0-9]([a-z0-9-]{0,30}[a-z0-9])?" s != null;
  isModel =
    s:
    builtins.isString s
    && s != ""
    && builtins.stringLength s <= 800
    && builtins.match ".*[[:cntrl:]].*" s == null;
  wellFormed =
    b:
    builtins.isAttrs b
    &&
      lib.attrNames b == [
        "kind"
        "machine"
        "model"
        "revision"
      ]
    && (
      b.machine == null || (builtins.isString b.machine && (b.machine == "box" || lib.elem b.machine ids))
    )
    && builtins.isString b.kind
    && isLabel b.kind
    && isModel b.model
    && builtins.isInt b.revision
    && b.revision >= 1;
  bad = lib.filter (a: !(isAlias a && wellFormed raw.${a})) (lib.attrNames raw);
in
{
  inherit nodes;
  bindings = lib.mapAttrs (_: b: {
    inherit (b)
      machine
      kind
      model
      revision
      ;
  }) (lib.filterAttrs (a: _: !(lib.elem a bad)) raw);
  errors =
    lib.optional (!(lib.elem version versions))
      "site/nodes.json declares schemaVersion ${builtins.toJSON version}, but this engine understands ${builtins.toJSON versions}."
    ++ lib.optional (
      doc != null && version == 1 && doc ? bindings
    ) "site/nodes.json: schema 1 has no bindings; schema 2 does."
    ++ lib.optional (
      doc != null && version == 2 && !(doc ? bindings)
    ) "site/nodes.json: schema 2 carries `bindings` (empty when no alias is bound)."
    ++ map (
      a:
      "site/nodes.json: bindings.${builtins.toJSON a} is not a binding: an alias of the gateway's form, with machine (an enrolled node's id, \"box\" or null), kind (a label), model and a positive revision."
    ) bad;
}
