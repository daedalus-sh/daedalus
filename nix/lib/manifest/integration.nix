# A module read on the machines (`agent` in its module.json): its code is in
# the agent and the controller, so on the box it is a switch and what the
# manifest says. Its page, its tools and what a machine is asked for follow
# from the switch.
m:
{ lib, ... }:
{
  options.fleet.modules.${m.id}.enable = lib.mkEnableOption m.name;
}
