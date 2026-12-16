# Resolve only explicitly requested fields. Native modules supply generated
# files, device mounts, credentials and host-specific environment separately.
{ lib, fleet }:
id: name:
let
  m = fleet.moduleDefinitions.${id};
  run = m.runs.${name};
  component = m.components.${run.component};
  mount =
    key:
    let
      r = m.resources.${key};
      parts = lib.splitString "/" (r.data or "");
      source =
        if r ? state then
          "${fleet.stateRoot}/${r.state}"
        else if r ? data then
          lib.concatStringsSep "/" ([ fleet.data.${lib.head parts} ] ++ lib.tail parts)
        else
          throw "${id}.${key}: native mount required";
    in
    "${source}:${r.target}" + lib.optionalString (r ? mode) ":${r.mode}";
in
{
  inherit (run) environment;
  image = fleet.images.${component.pin};
  volumes = map mount run.mounts;
}
