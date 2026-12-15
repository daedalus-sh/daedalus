{ cfg, selected }:
let
  policies = cfg.workloadPolicies;
  proxyFor =
    id: key:
    let
      peer = cfg.networkPlan.${id}.peers.${key}.address or null;
    in
    if
      !builtins.elem key (cfg.forwardProxyPeers.${id} or [ ])
      || (policies.${id}.kind or null) != "direct"
      || peer == null
      || peer.protocol != "tcp"
      || peer.host == id
      || builtins.hasAttr peer.host selected
    then
      throw "Invalid forward proxy assignment for ${id}"
    else
      "http://${peer.host}:${toString peer.port}";
  proxyEnv =
    id: key:
    let
      url = proxyFor id key;
      local = "localhost,127.0.0.1,::1";
    in
    {
      HTTP_PROXY = url;
      HTTPS_PROXY = url;
      http_proxy = url;
      https_proxy = url;
      NO_PROXY = local;
      no_proxy = local;
    };
in
proxyEnv
