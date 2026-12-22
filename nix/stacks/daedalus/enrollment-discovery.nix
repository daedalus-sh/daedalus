# enrollment-discovery — how a new machine or phone on the LAN finds this box
# without being told its address: an SRV record under the LAN's search domain
# and the same service over mDNS. Both only name the private HTTPS site; what
# lets anyone in is the invitation it answers with. Part of the daedalus stack.
#
# On when this box is the LAN's resolver and DHCP server (it hands out the
# search domain the record lives under) and the control plane is private. On any
# other box it is simply absent: the address is typed or scanned instead.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (config.fleet) lanInterface lanDomain;
  web = config.fleet.webApps.daedalus;
  service = "_daedalus-enroll._tcp";
  port = 443;
  avahi = config.services.avahi.package;
in

{
  config =
    lib.mkIf
      (
        config.fleet.modules.daedalus.enable
        && config.fleet.modules.pihole.enable
        && config.fleet.dhcp.active
        && !web.exposeRemotely
      )
      {
        # The machine link's own SRV record stays independent of this one.
        fleet.dnsSrv = lib.mkAfter [
          {
            inherit service port;
            target = web.hostname;
          }
        ];

        # The discovery question originates on an ephemeral port, so replies
        # go directly back to that client. No global port or DNS resolver changes.
        fleet.inboundSockets.daedalus-enrollment-mdns = {
          port = 5353;
          proto = "udp";
          lanOnly = true;
        };
        # Updates reads the package version and upstream notes for this
        # informational row. The nixpkgs input pins the package.
        fleet.manualPins.avahi = {
          inherit (avahi) version;
          upstream = "avahi/avahi";
          pinnedIn = "flake.lock";
          note = "Avahi publishes the enrollment address on the LAN. It updates with nixpkgs.";
        };
        fleet.census.checks.enrollment-discovery = {
          description = "The LAN resolver and Avahi advertise the private enrollment service";
          command =
            config.fleet.census.mkCheck "enrollment-discovery"
              [
                avahi
                pkgs.coreutils
                pkgs.dnsutils
                pkgs.gawk
                pkgs.gnugrep
              ]
              {
                SERVICE = service;
                PORT = toString port;
                HOST = web.hostname;
                DOMAIN = lanDomain;
                INTERFACE = lanInterface;
              }
              ./assets/census-enrollment-discovery.sh;
        };
        fleet.daedalus.viewer.units = [ "avahi-daemon" ];
        fleet.monitoredJobs.avahi-daemon = { };

        services.avahi = {
          enable = true;
          openFirewall = false;
          wideArea = false;
          settings = {
            wide-area.enable-wide-area = false;
            reflector.enable-reflector = false;
            server = {
              allow-interfaces = [ lanInterface ];
              use-ipv4 = true;
              use-ipv6 = false;
            };
            publish = {
              disable-publishing = false;
              disable-user-service-publishing = true;
              publish-addresses = false;
              publish-hinfo = false;
              publish-workstation = false;
              publish-domain = false;
            };
          };
          extraServiceFiles.daedalus-enrollment = ''
            <?xml version="1.0" standalone="no"?>
            <!DOCTYPE service-group SYSTEM "avahi-service.dtd">
            <service-group>
              <name replace-wildcards="no">Daedalus</name>
              <service protocol="ipv4">
                <type>${service}</type>
                <host-name>${lib.escapeXML web.hostname}.</host-name>
                <port>${toString port}</port>
              </service>
            </service-group>
          '';
        };
      };
}
