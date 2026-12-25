# A value of the plan: a text, or a list of pieces where some of it is known
# only to the machine that runs the app (agent/plan/src/document.rs).
{ lib }:
rec {
  pieces = lib.toList;
  # The secrets a value has in it, by name.
  secrets = value: lib.concatMap (p: lib.optional (p ? secret) p.secret) (pieces value);
  # Every value of an app: its variables and the texts of its files.
  ofApp =
    app:
    lib.concatMap (r: lib.attrValues r.environment) (lib.attrValues app.runs)
    ++ lib.concatMap (f: lib.optional (f ? text) f.text) (lib.attrValues (app.files or { }));
  asksForAnother = app: lib.any (v: lib.any (p: p ? peer) (pieces v)) (ofApp app);
}
