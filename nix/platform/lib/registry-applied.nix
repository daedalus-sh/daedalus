# Drift readers compare the applied schema v2 runtime fields. Build settings
# and variable references stay in the desired document for the deploy owner.
doc: {
  inherit (doc) schemaVersion;
  apps = builtins.mapAttrs (
    _: app:
    (builtins.removeAttrs app [
      "build"
      "variables"
    ])
    // {
      sourceMode = app.sourceMode or "registry";
    }
  ) doc.apps;
}
