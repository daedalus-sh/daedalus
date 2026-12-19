# intercept — a man-in-the-middle proxy for this box's own containers
# (mitmproxy/mitmproxy, MIT). A container attached to it sends every outbound
# HTTP and HTTPS request through it, so each request can be seen and, later,
# answered by a rule instead of the real upstream (a mocked indexer, a faked
# API error). A request no rule claims passes through unchanged.
#
# Daedalus shows it under Network › Intercept: the tenants, the rules, the
# CA, the last requests and the logs.
#
# ── attaching a container ──────────────────────────────────────────────
#
# One line, in the TENANT's own module, inside its switch:
#
#   fleet.intercept.tenants.<container>.note = "why it is attached";
#
# This module then gives that container, while this stack is on:
#   - the `intercept` bridge, where the proxy is `intercept:8080`;
#   - HTTP_PROXY / HTTPS_PROXY (both cases) and NO_PROXY for loopback;
#     NODE_USE_ENV_PROXY=1, so Node ≥ 24's own fetch honours them too;
#   - trust in the intercept CA: /etc/intercept (read-only) holds ca.crt and
#     ca-bundle.crt (the system roots plus that CA), named by SSL_CERT_FILE
#     (OpenSSL, Go, Rust's rustls-native-certs), REQUESTS_CA_BUNDLE and
#     CURL_CA_BUNDLE, and NODE_EXTRA_CA_CERTS (Node adds it to its own roots);
#   - ordering after the CA and the proxy. Egress fails closed: with the
#     proxy down, the tenant's outbound HTTP fails rather than going round it.
# Delete the line and the next rebuild puts the container back on its own
# path. Non-HTTP traffic (Postgres, SMTP, DNS) never goes through the proxy.
#
# A client that ignores proxy variables goes round the proxy, and one that
# pins certificates or ships its own roots (Python's certifi without
# REQUESTS_CA_BUNDLE) fails its TLS handshake: the tab lists those as
# `tls-failed`, per host.
#
# ── rules ──────────────────────────────────────────────────────────────
#
# One file each, assets/addons/rules/<id>.py: a plain mitmproxy script
# (hooks `request`, `response`, …; https://docs.mitmproxy.org/stable/addons/
# overview/). Every file in the folder is loaded, in name order, before
# tap.py. A rule owes one line, `flow.metadata["rule"] = "<id>"`, on each
# flow it answers or changes: the tab then shows the request as mocked and
# counts the rule's hit. Its module docstring is its description there.
# Answer in `request` (set flow.response) to skip the upstream, which is
# the only way for a host that does not exist (the proxy dials lazily so
# that works over HTTPS too); edit flow.response in `response` to change a
# real answer. print() lands in the proxy's log. A file is a store path, so
# a change is a rebuild, which restarts the proxy (and empties mitmweb).
#
# ── the CA ─────────────────────────────────────────────────────────────
#
# Minted on the box by intercept-ca (assets/ca.sh) under
# <machineState>/intercept, and mitmproxy mints a certificate per host from
# it. Whoever holds its key can impersonate any host to every tenant, so it
# stays in machine state (snapshotted, never in the checkout), only tenants
# trust it, and the host never does. Rotate: delete <machineState>/intercept,
# then `systemctl restart intercept-ca podman-intercept` and each tenant.
#
# ── what it records, and where ─────────────────────────────────────────
#
# assets/addons/tap.py: method, host, path (sensitive query values
# redacted), status, sizes, timing and tenant, never a header or a body, as
# one JSON line per request in the log (Loki, stack "intercept"), Prometheus
# counters on :8082/metrics (job "intercept"), and the last requests in
# memory on :8082/api/state, which Daedalus reads. The proxy joins the
# monitoring bridge so Prometheus and Daedalus reach :8082, and a pair
# bridge with the control plane's services reader alone
# (`daedalus-services-intercept`, `fleet.daedalus.interceptReader`), which
# reads /api/state there once the controller owns it. So the addon
# refuses to proxy single-label hosts: a tenant cannot reach `prometheus` or
# `loki` through it. No host port.
#
# ── the UI: mitm.<domain> ──────────────────────────────────────────────
#
# mitmweb's own interface (:8081): every flow in full, headers and bodies,
# with its filter, intercept-and-edit, replay and export. LAN-only, behind
# the Pocket ID gate, admins only — those bodies carry every tenant's keys.
# It is a webApp like any other, plus two things a third-party login needs:
#   - `isolated`: traefik reaches it over a private bridge (iso-mitm);
#   - `proxyProof`: traefik stamps each request it let through with a
#     per-boot secret, and the addon REPLACES mitmweb's own token login with
#     a check of that stamp (mitmweb's password is refused outright). The
#     proof is the control: the container also sits on the tenants' and the
#     monitoring bridge, and a peer dialling :8081 there holds no proof.
# mitmweb keeps the last 2000 flows (INTERCEPT_MAX_FLOWS) and drops older
# ones; a restart empties it, the logs keep the history.

{
  config,
  lib,
  pkgs,
  mkRootlessContainer,
  ...
}:

let
  cfg = config.fleet.intercept;

  image = config.fleet.images.intercept;
  version = lib.head (builtins.match "[^:]+:([^@]+)@.*" image);

  proxyPort = 8080;
  webPort = 8081;
  apiPort = 8082;
  proxyUrl = "http://intercept:${toString proxyPort}";

  caDir = "${config.fleet.machineState}/intercept";
  trustDir = "/run/intercept-trust";
  confdir = "/home/mitmproxy/.mitmproxy";

  caScript = pkgs.writeShellApplication {
    name = "intercept-ca";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.openssl
    ];
    text = ''
      CA_DIR=${lib.escapeShellArg caDir}
      OWNER=${lib.escapeShellArg config.fleet.operator.user}
      GROUP=${lib.escapeShellArg config.fleet.operator.group}
      CN=${lib.escapeShellArg "${config.networking.hostName} intercept CA"}
      TRUST_DIR=${lib.escapeShellArg trustDir}
      SYSTEM_BUNDLE=${lib.escapeShellArg "${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt"}
      ${builtins.readFile ./assets/ca.sh}
    '';
  };

  tenantNotes = lib.mapAttrs (_: t: t.note) cfg.tenants;

  # Every rules/<id>.py, each loaded as its own script, before tap.py so the
  # tap's hooks run last and see what a rule did.
  ruleFiles = lib.sort lib.lessThan (
    lib.attrNames (
      lib.filterAttrs (n: t: t == "regular" && lib.hasSuffix ".py" n) (
        builtins.readDir ./assets/addons/rules
      )
    )
  );

  tenantEnv = {
    HTTP_PROXY = proxyUrl;
    HTTPS_PROXY = proxyUrl;
    http_proxy = proxyUrl;
    https_proxy = proxyUrl;
    NO_PROXY = "localhost,127.0.0.1,::1";
    no_proxy = "localhost,127.0.0.1,::1";
    NODE_USE_ENV_PROXY = "1";
    SSL_CERT_FILE = "/etc/intercept/ca-bundle.crt";
    REQUESTS_CA_BUNDLE = "/etc/intercept/ca-bundle.crt";
    CURL_CA_BUNDLE = "/etc/intercept/ca-bundle.crt";
    NODE_EXTRA_CA_CERTS = "/etc/intercept/ca.crt";
  };
in
{
  # Declared whatever the switch says: tenants write to it from their own
  # modules, and a stack that is off must not break their evaluation.
  options.fleet.intercept.tenants = lib.mkOption {
    type = lib.types.attrsOf (
      lib.types.submodule {
        options.note = lib.mkOption {
          type = lib.types.str;
          default = "";
          description = "Why this container is attached, shown on Network › Intercept.";
        };
      }
    );
    default = { };
    description = ''
      Containers whose outbound HTTP(S) goes through the intercept proxy,
      keyed by container name. Written by each tenant's own module.
    '';
  };

  options.fleet.modules.intercept.enable = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = "intercept — the man-in-the-middle proxy containers can be attached to.";
  };

  config = lib.mkIf config.fleet.modules.intercept.enable (
    lib.mkMerge [
      {
        fleet.networkRuns.intercept.priority = [
          "iso-mitm"
          "intercept"
          "monitoring"
          "daedalus-services-intercept"
        ];
        fleet.networkRuns.intercept.attachments = [
          "intercept"
          "monitoring"
          "daedalus-services-intercept"
        ];
        fleet.daedalus.interceptReader = {
          bridge = "daedalus-services-intercept";
          host = "intercept";
          port = apiPort;
        };

        fleet.logStacks.intercept = [ "intercept" ];
        fleet.daedalus.metricInputs."network.intercept.metrics" = "INTERCEPT";
        fleet.daedalus.viewer.units = [ "intercept-ca" ];

        # mitmweb's UI. Admins only: its flows hold every tenant's secrets.
        fleet.webApps.mitm = {
          serviceName = "intercept";
          port = webPort;
          auth = "oidc";
          authGroups = [ "admins" ];
          isolated = true;
          proxyProof = true;
          # A static file mitmweb serves without signing in: a 502 when
          # mitmweb is down, where the gated pages would answer 403 anyway.
          healthPath = "/static/favicon.ico";
        };
        fleet.bridgeSubnets.iso-mitm = lib.mkDefault (
          config.fleet.allocations.subnet "iso-mitm" "10.89.36.0/24"
        );

        # The gate's client: its consent copy and logo (custom/sso-logos/mitm.png).
        fleet.ssoClients.mitm = {
          displayName = "mitmproxy";
          description = "What the attached containers send, and what comes back";
        };

        fleet.prometheusScrapes = [
          {
            job_name = "intercept";
            static_configs = [ { targets = [ "intercept:${toString apiPort}" ]; } ];
          }
        ];

        # Network › Intercept: the version, where to read the state, and the
        # tenants nix declared (so the tab lists them with the proxy down).
        fleet.dashboard.intercept = {
          env = {
            INTERCEPT_VERSION = version;
            INTERCEPT_API = "http://intercept:${toString apiPort}";
            INTERCEPT_TENANTS = builtins.toJSON tenantNotes;
          };
          bridges = [ "monitoring" ];
        };

        systemd.services.intercept-ca = {
          description = "Mint the intercept CA and render its tenants' trust bundle";
          wantedBy = [ "multi-user.target" ];
          before = [ "podman-intercept.service" ];
          after = [ "local-fs.target" ];
          serviceConfig = {
            Type = "oneshot";
            RemainAfterExit = true;
            ExecStart = lib.getExe caScript;
          };
        };

        systemd.services.podman-intercept = {
          requires = [ "intercept-ca.service" ];
          after = [ "intercept-ca.service" ];
        };

        virtualisation.oci-containers.containers.intercept = mkRootlessContainer {
          inherit image;
          cmd = [
            "mitmweb"
            "--mode"
            "regular@${toString proxyPort}"
            "--web-host"
            "0.0.0.0"
            "--web-port"
            (toString webPort)
            "--set"
            "web_open_browser=false"
            "--set"
            "confdir=${confdir}"
            # Its own info lines are one "server connect" per connection
            # (and the start-up URL with mitmweb's own token, which the
            # addon makes inert anyway).
            "--set"
            "termlog_verbosity=warn"
            # Large bodies stream through instead of being held in memory.
            "--set"
            "stream_large_bodies=2m"
            # Dial the upstream only when a request needs it, so a rule can
            # answer for a host that does not exist (eager connects on
            # CONNECT and fails before any rule runs).
            "--set"
            "connection_strategy=lazy"
          ]
          ++ lib.concatMap (f: [
            "-s"
            "/addons/rules/${f}"
          ]) ruleFiles
          ++ [
            "-s"
            "/addons/tap.py"
          ];
          environment = {
            INTERCEPT_API_PORT = toString apiPort;
            INTERCEPT_TENANTS = builtins.toJSON tenantNotes;
          };
          volumes = [
            "${caDir}:${confdir}"
            "${./assets/addons}:/addons:ro"
          ];
        };
      }

      # Every tenant: the bridge, the variables, the trust, the ordering.
      {
        fleet.networkRuns = lib.mapAttrs (_: _: { attachments = [ "intercept" ]; }) cfg.tenants;

        virtualisation.oci-containers.containers = lib.mapAttrs (_: _: {
          environment = tenantEnv;
          volumes = [ "${trustDir}:/etc/intercept:ro" ];
        }) cfg.tenants;

        systemd.services = lib.mapAttrs' (
          name: _:
          lib.nameValuePair "podman-${name}" {
            requires = [ "intercept-ca.service" ];
            wants = [ "podman-intercept.service" ];
            after = [
              "intercept-ca.service"
              "podman-intercept.service"
            ];
          }
        ) cfg.tenants;
      }
    ]
  );
}
