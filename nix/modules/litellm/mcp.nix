# The MCP registry — `fleet.services.connectors.<Alias>`.
#
# LiteLLM fronts every MCP server the box offers, so a client presents
# one gateway virtual key and never holds TickTick's personal token or
# Grocy's API key. This file is the single declaration of which servers
# exist; three things derive from it, none maintained by hand:
#
#   - the `mcp_servers:` block of litellm's config.yaml — rendered here
#     as `mcpConfigYaml` and appended by litellm.nix. JSON is valid
#     YAML, so a flow mapping under a block key keeps the whole thing
#     pure string templating with no IFD (same trick as the generated
#     oidc middlewares in the traefik module).
#   - the cfweb traefik router, whose rule carries one PathPrefix per
#     published server.
#   - the Cloudflare tunnel CNAME, emitted only when something is
#     actually published.
#
# ── the attr name is the alias is the URL path ─────────────────────────
#
# LiteLLM serves each server at `/<alias>/mcp`, and the union of
# whatever a key may reach at `/mcp/`. Tool names are prefixed
# `<Alias>-<tool>` on BOTH, so the per-server endpoints are a filter,
# not a second namespace — a client can move between them without
# anything that references a tool name breaking.
#
# ── why publication is per-server and opt-in ───────────────────────────
#
# `/mcp/` is deliberately NOT in the generated rule. Publishing the
# union would mean every server declared here becomes reachable from
# the internet the moment it is declared — the box's public surface
# would change with no line of nix saying so. One `exposeRemotely` per
# server keeps that an explicit act, and the default fails closed.
#
# Everything else on the gateway — the admin UI, /login, /v1/* — has no
# cfweb router at all, so traefik 404s it through the tunnel. That is
# what makes publishing the MCP paths safe WITHOUT putting a forward-auth
# gate on the gateway's hostname: LAN behaviour is untouched, and LAN
# clients keep reaching /v1 on it.
#
# Authentication on the published paths is the edge's
# (`fleet.modules.litellm.edge`, the host's resource server): an
# identity-provider sign-in, its token good for that one server. The edge forwards
# with the `claude` virtual key, scoped by `fleet.services.gatewayClients.<k>.mcpServers`
# — default-deny, so the key reaches no server it was not granted.

{
  config,
  lib,
  ...
}:

let
  cfg = config.fleet.services.connectors;
  inherit (config.fleet.modules.litellm) edge;

  exposed = lib.filterAttrs (_: s: s.exposeRemotely) cfg;

  # The gateway's own hostname, read from the webApp rather than
  # restated — the LAN router and this one must agree by construction.
  inherit (config.fleet.webApps.litellm) hostname;

  # LiteLLM's on-disk shape. `alias` and `mcp_info.server_name` are both
  # the attr name: the ledger, the UI and the URL path all key on it, so
  # letting them drift apart would be three names for one server.
  wireShape =
    name: s:
    {
      alias = name;
      inherit (s) url transport description;
    }
    // lib.optionalAttrs (s.authType != null) { auth_type = s.authType; }
    // lib.optionalAttrs (s.authValue != null) { auth_value = s.authValue; }
    // {
      mcp_info = {
        server_name = name;
      }
      // lib.optionalAttrs (s.logoUrl != null) { logo_url = s.logoUrl; };
    };

  # ── why the OAuth endpoints are NOT published ──────────────────────
  #
  # LiteLLM also serves an OAuth authorization server for MCP
  # (/v1/mcp/oauth/{authorize,token} plus two /.well-known documents),
  # and publishing it would let a client negotiate instead of carrying a
  # static Bearer. It is left unrouted deliberately.
  #
  # Clients here authenticate with a virtual key
  # (`Authorization: Bearer`), so the flow is never entered — and
  # LiteLLM sends no `WWW-Authenticate` header on its 401s, so nothing
  # steers a spec-compliant client toward discovery either. Routing them
  # would buy nothing and cost the only UNAUTHENTICATED code path on the
  # public surface: both endpoints parse attacker-controlled input
  # before any credential is checked (/token validates a form body,
  # /authorize a query string). Everything else published here either
  # 401s before litellm does work, or 404s at traefik.
  #
  # Re-add these three prefixes if a client ever needs the negotiated
  # flow — a claude.ai custom connector might:
  #   PathPrefix(`/v1/mcp/oauth`)
  #   PathPrefix(`/.well-known/oauth-protected-resource`)
  #   PathPrefix(`/.well-known/oauth-authorization-server`)
  # /authorize already enforces a loopback-only redirect_uri, which
  # forecloses the code-interception attack, so it is a defensible thing
  # to publish — just not for free.

  serverPaths = lib.mapAttrsToList (n: _: "/${n}/mcp") exposed;
in
{
  options.fleet = {
    mcpConfigYaml = lib.mkOption {
      type = lib.types.str;
      readOnly = true;
      default =
        if cfg == { } then "" else "\nmcp_servers: " + builtins.toJSON (lib.mapAttrs wireShape cfg) + "\n";
      description = ''
        Read-only: the `mcp_servers:` block, rendered from
        `fleet.services.connectors` for appending to litellm's config.yaml.
        Consumed by the litellm module only — reference it, never restate the
        wire shape.
      '';
    };
  };

  config = lib.mkIf config.fleet.modules.litellm.enable {
    # The key the edge forwards the off-box client's requests with
    # (its consumer, which the host names); it never
    # leaves the box. Rotate by deleting its line from virtual-keys.env
    # and rebuilding.
    #
    # `models` is narrow on purpose. The published router carries no
    # /v1 path, so this key cannot reach a model through the tunnel at
    # all; the list only bounds what it could do if it were ever used on
    # the LAN. Every route on the gateway is a self-hosted model.
    # Grants track the published set: a server reachable through the
    # tunnel is one this key may call, so `exposeRemotely` stays the
    # single decision. Pin an explicit list here if a server should ever
    # be published for some other client but not this one.
    fleet.services.gatewayClients.claude = {
      models = [
        "smart"
      ];
      mcpServers = lib.attrNames exposed;
    };

    # The key this box's own Claude Code sessions present, on the LAN: the
    # platform's claude module renders it into `.mcp.json` beside the
    # servers it reaches here. Each stack that serves the sessions adds its
    # alias to `mcpServers`; the
    # model list only bounds a misuse, as `claude`'s does.
    fleet.services.gatewayClients.claude-code.models = [ "smart" ];

    # One cfweb router for every published server. Named -mcp so it
    # cannot collide with the generated `litellm.yml` route file (the
    # rules dir is one flat namespace and a raw rule would silently win).
    fleet.httpPaths.litellm-mcp = lib.mkIf (exposed != { } && edge != null) {
      inherit hostname;
      reach = "publicOnly";
      routes.litellm-mcp-cf = {
        prefixes = serverPaths ++ [ "/.well-known/oauth-protected-resource/" ];
        # Discovery and Pocket ID sign-in stay on the edge.
        inherit (edge) service url;
      };
    };

    # The tunnel CNAME. litellm's webApp is deliberately not
    # `exposeRemotely`, so nothing else emits one for this hostname.
    fleet.cloudflareRoutes = lib.optionalAttrs (exposed != { }) {
      litellm-mcp = { inherit hostname; };
    };

    assertions = [
      {
        assertion = lib.filterAttrs (_: s: s.exposeRemotely) cfg == { } || edge != null;
        message = "fleet.services.connectors publishes a server (exposeRemotely), but fleet.modules.litellm.edge names no resource server to authenticate it: the published paths would have no sign-in.";
      }
      {
        assertion = lib.all (s: s.authValue == null || lib.hasPrefix "os.environ/" s.authValue) (
          lib.attrValues cfg
        );
        message = ''
          fleet.services.connectors: `authValue` must be an `os.environ/VAR`
          reference — a literal credential would be rendered into a
          world-readable /nix/store config file.
        '';
      }
    ]
    # A virtual key granting a server that does not exist is the silent
    # failure keys.nix warns about: tools/list answers with an empty
    # array rather than an error, so the caller just loses its tools.
    # With a declared registry that typo is an eval error instead.
    ++ lib.mapAttrsToList (n: k: {
      assertion = lib.all (s: cfg ? ${s}) k.mcpServers;
      message =
        let
          missing = lib.filter (s: !(cfg ? ${s})) k.mcpServers;
        in
        ''
          fleet.services.gatewayClients.${n}.mcpServers names undeclared MCP
          server(s): ${lib.concatStringsSep ", " missing}. Declare them in
          fleet.services.connectors, or fix the spelling — an unmatched name is
          granted silently and the key simply sees no tools.
        '';
    }) config.fleet.services.gatewayClients;
  };
}
