{
  config,
  lib,
  options,
  ...
}:

# The nodes — the other machines on this network that run the agent, as the
# nix side sees them.
#
# A node joins by approval on the control plane and lives in its database:
# identity, key, address, what its agent last said. What NIX needs of a node
# is much less, and it is data the operator can read in a diff: which
# machines exist, what each is called, what each offers (a model server on a
# port). That subset is `site/nodes.json`, committed by the controller on
# every policy change (stacks/daedalus/host/nodes-file.sh),
# read by platform/site.nix into `fleet.nodes`, and consumed by
# whichever stacks care — the AI gateway dials a node's model server, the
# uptime monitor probes it, the log bridge scrapes it. None of those owns
# the machine, which is why the option is the platform's.
#
# Since schema 2 (Daedalus 1.0 wave 6.6.6) the file also holds the model
# bindings, read into `fleet.nodeBindings`: the computers the operator
# gave each model alias to, in order, and its two switches (Computers › What
# each does, `placement.assign`), with the revision the next change must name.
# The control plane is their writer and the one that picks a computer for
# each request; nothing in nix routes by them, so they are declared, checked
# (lib/nodes-lib.nix) and handed back in the `nodes` export, which is how
# the page tells a binding that waits for an Apply.
#
# No MAC address and no IP address in it, on purpose. A device inventory is
# not for a git history, private or not (the household's DHCP reservations
# are sops ciphertext for the same reason), and an address that the DHCP
# pool hands out is not a fact to pin in a rebuild. The name is enough: the
# control plane writes the node's MAC-to-name binding to a runtime file the
# resolver reads (stacks/daedalus: `nodes/dhcp-hosts`, copied under
# /run/daedalus-nodes and picked up by dnsmasq's `dhcp-hostsdir`), so the
# lease gets the node's name whatever address it draws, and every consumer
# dials `<name>.<lanDomain>`.
#
# `fleet.lanDomain` is declared here rather than in the resolver's module
# because a node's LAN name is composed by consumers that may run on a host
# whose resolver is something else; the pihole module serves it.

let
  cfg = config.fleet;

  # A DNS label, as the control plane validates a node's name: lowercase,
  # digits, inner hyphens, at most 32 characters.
  isLabel = s: builtins.match "[a-z0-9]([a-z0-9-]{0,30}[a-z0-9])?" s != null;

  names = map (n: n.name) cfg.nodes;
  duplicates = lib.filter (n: lib.count (m: m == n) names > 1) (lib.unique names);
in
{
  options.fleet = {
    lanDomain = lib.mkOption {
      type = lib.types.str;
      default = "lan";
      description = ''
        The LAN's own DNS domain: every DHCP lease and reservation answers
        as `<hostname>.<lanDomain>`, and a node's LAN name is
        `<name>.<lanDomain>`. The resolver module (pihole) serves it; a host
        with another resolver sets this to whatever that one serves.
      '';
    };

    nodes = lib.mkOption {
      type = lib.types.listOf (
        lib.types.submodule {
          options = {
            id = lib.mkOption {
              type = lib.types.str;
              description = "The node's id, as the control plane assigned it at enrolment.";
            };
            name = lib.mkOption {
              type = lib.types.str;
              example = "gpu-box";
              description = "The node's name on the network: a DNS label, unique among the nodes. `<name>.<lanDomain>` is how the box dials it.";
            };
            os = lib.mkOption {
              type = lib.types.enum [
                "windows"
                "macos"
                "linux"
              ];
              description = "What the node runs, as its agent reported.";
            };
            providers = lib.mkOption {
              type = lib.types.attrsOf (
                lib.types.submodule {
                  options.port = lib.mkOption {
                    type = lib.types.port;
                    description = "The port the provider listens on, reachable from this box.";
                  };
                }
              );
              default = { };
              example = {
                lemonade.port = 13305;
              };
              description = ''
                What the node offers the cluster, by kind (`lemonade`, an
                OpenAI-compatible model server), with only what a consumer
                needs to dial it. A provider absent here is one the operator
                chose not to offer, whatever the machine runs.
              '';
            };
          };
        }
      );
      default = [ ];
      description = ''
        The approved nodes, from `site/nodes.json` (platform/site.nix). What
        nix needs of a machine that runs the agent, and nothing more.
      '';
    };

    nodeBindings = lib.mkOption {
      type = lib.types.attrsOf (
        lib.types.submodule {
          options = {
            machine = lib.mkOption {
              type = lib.types.nullOr lib.types.str;
              description = "The machine that serves the alias: a node's id in `fleet.nodes`, `box` for this box's own provider, or null when no machine does (withdrawn, or its machine left).";
            };
            kind = lib.mkOption {
              type = lib.types.str;
              example = "lemonade";
              description = "The provider kind it is served from.";
            };
            model = lib.mkOption {
              type = lib.types.str;
              description = "The model id, as the provider names it.";
            };
            revision = lib.mkOption {
              type = lib.types.ints.positive;
              description = "The binding's stored revision: an assignment names it, and every change moves it on by one.";
            };
            also = lib.mkOption {
              type = lib.types.listOf (lib.types.attrsOf lib.types.str);
              default = [ ];
              description = "The other computers that may answer, in the order they are preferred: machine, kind and model of each.";
            };
            wake = lib.mkOption {
              type = lib.types.bool;
              default = false;
              description = "Wake one of them when none is awake.";
            };
            outside = lib.mkOption {
              type = lib.types.nullOr lib.types.str;
              default = null;
              description = "The outside model, which may cost money, that answers when none of them can.";
            };
          };
        }
      );
      default = { };
      example = {
        chat = {
          machine = "a2272f1b0bdac468";
          kind = "lemonade";
          model = "Qwen3-8B-GGUF";
          revision = 1;
        };
      };
      description = ''
        The model bindings, by alias, from `site/nodes.json` (schema 2,
        platform/site.nix): which machine serves each alias, as the operator
        assigned it. Written by the control plane only.
      '';
    };

    # Read-only views for the consumers, so each does not re-derive the
    # naming rule.
    nodeHost = lib.mkOption {
      type = lib.types.functionTo lib.types.str;
      readOnly = true;
      default = node: "${node.name}.${cfg.lanDomain}";
      description = "A node's LAN name: `<name>.<lanDomain>`.";
    };
    nodesOffering = lib.mkOption {
      type = lib.types.functionTo options.fleet.nodes.type;
      readOnly = true;
      default = provider: lib.filter (n: n.providers ? ${provider}) cfg.nodes;
      defaultText = lib.literalExpression "provider: lib.filter (n: n.providers ? \${provider}) config.fleet.nodes";
      description = "The nodes that offer a provider of that kind (`nodesOffering \"lemonade\"`), as `fleet.nodes` lists them.";
    };
  };

  # The domain the app must not guess. Every synced LiteLLM route, and the
  # name Devices shows, is `<node>.<lanDomain>` — so a host that
  # sets this to anything but the default would otherwise have daedalus
  # writing routes to a hostname that does not exist. Contributed here, where
  # the option is declared, rather than from the resolver: a box can carry
  # nodes without running pi-hole.
  config.fleet.export.domains.network.data.lanDomain = cfg.lanDomain;

  # The bindings this generation was built with, beside the nodes export's
  # `built` (stacks/daedalus/daedalus-nodes.nix): a stored binding that is
  # not this one waits for an Apply. None, no key: a generation before 6.6.6
  # had none either.
  config.fleet.export.domains.nodes.data = lib.mkIf (cfg.nodeBindings != { }) {
    bindings = cfg.nodeBindings;
  };

  # A provider with a window of its own (Lemonade's web UI) is published per
  # node that offers it, as `<kind>-<name>.<baseDomain>`: HTTPS on the LAN
  # through traefik, behind the sign-in gate, never through the tunnel. The
  # app links it and spells the same name (ui/src/lib/providers/kinds.ts
  # `providerUiHost`), and tells the node's agent to accept it as an origin.
  # The probe is Lemonade's unauthenticated liveness path, in the `machines`
  # probe group: a machine that is off fails it by design, and "Machine Link
  # Down" / "Model Server Down" already say so, so the generic web-app alert
  # leaves it out.
  config.fleet.webApps = lib.listToAttrs (
    map (
      n:
      lib.nameValuePair "lemonade-${n.name}" {
        serviceUrl = "http://${cfg.nodeHost n}:${toString n.providers.lemonade.port}";
        auth = "oidc";
        healthPath = "/live";
        probeGroup = "machines";
      }
    ) (cfg.nodesOffering "lemonade")
  );

  config.assertions = [
    {
      assertion = duplicates == [ ];
      message = "fleet.nodes: two nodes share the name ${builtins.toJSON duplicates}; a node's name is its address on the network and must be unique.";
    }
    {
      assertion = lib.all isLabel names;
      message = "fleet.nodes: a node's name must be a DNS label (lowercase letters, digits, inner hyphens, at most 32 characters); got ${
        builtins.toJSON (lib.filter (n: !isLabel n) names)
      }.";
    }
  ];
}
