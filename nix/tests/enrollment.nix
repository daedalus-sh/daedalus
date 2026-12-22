# Joining works on a box whose owner configured nothing for it
# (nix/stacks/daedalus/enrollment.nix): the authority, the first start and the
# MCP token family are on wherever the control plane is; the VPN broker comes
# with wg-easy alone, LAN discovery only where this box is the LAN's resolver
# and DHCP server. Evaluated, and the scripts no unit names are built, which
# is when shellcheck reads them.
{
  pkgs,
  example,
  minimal,
  all,
}:
let
  inherit (pkgs) lib;
  must = what: ok: ok || throw "enrollment: ${what}";
  unit = host: host.config.systemd.services.daedalus-controller;
  vpn = host: host.config.virtualisation.oci-containers.containers ? daedalus-vpn;
  found = host: lib.any (s: s.service == "_daedalus-enroll._tcp") host.config.fleet.dnsSrv;
  dhcp = example.extendModules { modules = [ { fleet.dhcp.active = lib.mkForce true; } ]; };
  public = dhcp.extendModules {
    modules = [ { fleet.webApps.daedalus.exposeRemotely = lib.mkForce true; } ];
  };
  on =
    name: host:
    let
      u = unit host;
    in
    map
      (
        v: must "${name} does not name ${v}" (lib.any (lib.hasPrefix "${v}=/") u.serviceConfig.Environment)
      )
      [
        "DAEDALUS_ENROLLMENT_AUTHORITY"
        "DAEDALUS_ENROLLMENT_WITNESS"
      ]
    ++ [
      (must "${name} has no first start as root" (lib.hasPrefix "+/" u.serviceConfig.ExecStartPre))
      (must "${name} names no witness of revoked MCP tokens" (u.environment ? DAEDALUS_MCP_TOKEN_WITNESS))
    ];
  commands = [
    "daedalus-access-invite"
    "daedalus-access-grants"
    "daedalus-access-repair"
    "daedalus-access-setup"
    "daedalus-mcp-reseal"
  ];
  built =
    lib.filter (p: lib.elem (p.name or "") commands) dhcp.config.environment.systemPackages
    ++ map (c: dhcp.config.fleet.census.checks.${c}.command) [
      "enrollment-authority"
      "enrollment-discovery"
    ];
in
assert lib.all lib.id (
  on "example-host" example ++ on "daedalus-minimal" minimal ++ on "all-modules" all
);
assert must "a broker without wg-easy" (!vpn example && !vpn minimal);
assert must "no broker beside wg-easy" (vpn all);
assert must "discovery without this box's DHCP" (
  !found example && !example.config.services.avahi.enable
);
assert must "discovery without this box's DNS" (!found minimal);
assert must "no discovery where the box is the LAN's DNS and DHCP" (
  found dhcp && dhcp.config.services.avahi.enable
);
assert must "a public control plane announced on the LAN" (!found public);
assert must "a command is missing" (lib.length built == lib.length commands + 2);
pkgs.runCommand "enrollment" { } "echo ${toString built} > $out"
