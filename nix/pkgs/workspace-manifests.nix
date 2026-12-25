# The manifest of every member of the agent's workspace. Cargo refuses to build
# one member while another's manifest is missing, so a package that builds
# inside the workspace takes them all from here and lists none itself.
let
  agent = ../../agent;
  inherit ((builtins.fromTOML (builtins.readFile (agent + "/Cargo.toml"))).workspace) members;
in
[
  (agent + "/Cargo.toml")
  (agent + "/Cargo.lock")
]
++ map (member: agent + "/${member}/Cargo.toml") (builtins.filter (member: member != ".") members)
