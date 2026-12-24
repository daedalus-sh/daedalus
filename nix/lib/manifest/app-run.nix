# Resolve only explicitly requested fields. Native modules supply generated
# files, device mounts, credentials and host-specific environment separately.
{ lib, fleet }:
let
  inherit (import ./here.nix { inherit lib fleet; }) appFolder;
in
id: name:
let
  m = fleet.moduleDefinitions.${id};
  run = m.runs.${name};
  component = m.components.${run.component};
  mount =
    key:
    let
      r = m.resources.${key};
      source =
        if r ? kind then appFolder id (r.folder or key) else throw "${id}.${key}: native mount required";
      # Another app's folder is read-only unless the manifest says more.
      mode =
        if r ? owner then
          lib.optionalString (r.mode or "ro" == "ro") ":ro"
        else
          lib.optionalString (r ? mode) ":${r.mode}";
    in
    "${source}:${r.target}${mode}";
in
{
  inherit (run) environment;
  image = fleet.images.${component.pin};
  volumes = map mount run.mounts;
}
