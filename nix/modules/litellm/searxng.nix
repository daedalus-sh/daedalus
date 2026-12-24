# searxng — self-hosted metasearch engine, the fleet's web-search
# backend. It lives in the litellm stack because the gateway owns the
# web-search capability: LiteLLM registers it as the `searxng` search
# tool (assets/config.yaml → POST /v1/search/searxng, plus the
# websearch_interception callback that runs it for any tool-calling
# client that sends a `web_search` tool). Open WebUI is a second,
# independent consumer — its in-chat RAG web search dials the SAME
# instance directly (http://searxng:8080), so both share one engine over
# the private `websearch` bridge.
#
# Internal only — no ingress, no host port. Reached solely by container
# DNS on the websearch bridge (aardvark-dns). settings.yml is bind-
# mounted from assets/; the real secret_key comes from SEARXNG_SECRET.

{
  config,
  lib,
  pkgs,
  mkRootlessContainer,
  ...
}:

let
  names = import ../../lib/names.nix;
  secretsDir = "${config.fleet.stateRoot}/ai/litellm/secrets";
  searxngSecretFile = "${secretsDir}/searxng-env";
in
{
  config = lib.mkIf config.fleet.modules.litellm.enable {
    # Private bridge shared with its two consumers (litellm, open-webui).
    fleet.networkRuns.searxng.attachments = [ "websearch" ];

    # Loki stack label — group searxng under the litellm stack (alloy tags
    # journal lines). The litellm container itself falls back to
    # stack=litellm by container name.
    fleet.logStacks.litellm = [ "searxng" ];

    # searxng announces at every start that it could not find an
    # X-Forwarded-For or X-Real-IP header, at ERROR. It is correct and it is
    # permanent: the instance is internal-only with no ingress, and both
    # callers dial it straight over the `websearch` bridge, so there is no
    # proxy and never was meant to be one. Not fixable in its config either —
    # `botdetection` initialises even when the limiter is off
    # (searx/limiter.py says so in as many words), and the check is
    # unconditional in botdetection/trusted_proxies.py.
    #
    # Dropped rather than tolerated because it is the ONLY line this
    # container emits, so leaving it turns a permanently-red panel into the
    # normal state and trains the eye to ignore red. Scoped to the exact
    # message: anything else searxng ever says still arrives.
    #
    # DELETE THIS if anything is ever put in front of searxng — at that point
    # the message stops being a statement of the architecture and starts
    # being a real report that the proxy is not passing headers.
    fleet.logDrops.searxng-no-proxy-by-design = {
      selector = "{container=\"searxng\"}";
      expression = "X-Forwarded-For nor X-Real-IP header is set";
      reason = "searxng_no_proxy_by_design";
    };

    # SEARXNG_SECRET — machine-generated on first boot into secrets/
    # (gitignored). Rotate = delete the file + rebuild; harmless, searxng
    # is stateless here and the key only signs transient URLs/sessions.
    systemd.services."searxng-secret-bootstrap" = {
      description = "Bootstrap searxng: generate SEARXNG_SECRET on first boot";
      before = [ "podman-searxng.service" ];
      wantedBy = [ "podman-searxng.service" ];
      after = [ "local-fs.target" ];
      path = [
        pkgs.openssl
        pkgs.coreutils
      ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        Restart = "on-failure";
        RestartSec = "5s";
      };
      script = ''
        set -eu
        install -d -m 0700 -o ${config.fleet.operator.user} -g ${config.fleet.operator.group} "${secretsDir}"
        if [ ! -e "${searxngSecretFile}" ]; then
          install -m 0600 -o ${config.fleet.operator.user} -g ${config.fleet.operator.group} /dev/stdin "${searxngSecretFile}" <<EOF
        SEARXNG_SECRET=$(openssl rand -hex 32)
        EOF
        fi
      '';
    };

    virtualisation.oci-containers.containers.searxng = mkRootlessContainer {
      image = config.fleet.images.searxng;

      volumes = [
        "${./assets/searxng/settings.yml}:/etc/searxng/settings.yml:ro"
        # Read even with the limiter off — botdetection initialises first
        # and warns at every start when this is absent. See the file.
        "${./assets/searxng/limiter.toml}:/etc/searxng/limiter.toml:ro"
      ];

      environment = {
        SEARXNG_BASE_URL = "http://searxng:8080/";
        # Wikipedia and OpenStreetMap refuse to register without it: their
        # user agent must name a way to reach whoever runs the instance
        # (Wikimedia's and OSM's API policies). The engine's public repo,
        # rather than a mailbox: it is sent with every one of their requests.
        SEARXNG_CONTACT_URL = "https://github.com/${names.repo}";
      };

      # SEARXNG_SECRET (machine-generated) overrides the placeholder
      # secret_key in settings.yml.
      environmentFiles = [ searxngSecretFile ];
    };
  };
}
