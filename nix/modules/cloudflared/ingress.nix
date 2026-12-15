# DNS still follows the public inventory. In proxy mode the dedicated
# cfweb entrypoint owns host and path matching, including the default 404.
{
  routes,
  proxyIngress,
  traefikEnabled,
}:
let
  proxy = "http://traefik:8888";
  entries = builtins.attrValues routes;
in
if proxyIngress then
  if !traefikEnabled || !(builtins.all (route: route.service == proxy) entries) then
    throw "cloudflared.proxyIngress requires Traefik and every public route to use ${proxy}"
  else
    [ { service = proxy; } ]
else
  map (route: { inherit (route) hostname service; }) entries ++ [ { service = "http_status:404"; } ]
