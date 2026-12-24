# DNS still follows the public inventory. In proxy mode the dedicated
# cfweb entrypoint owns host and path matching, including the default 404.
{
  routes,
  proxyIngress,
  # The proxy's door for the tunnel, null where there is none.
  proxy,
}:
let
  entries = builtins.attrValues routes;
in
if proxyIngress then
  if proxy == null || !(builtins.all (route: route.service == proxy) entries) then
    throw "cloudflared.proxyIngress requires a proxy here and every public route to go through it"
  else
    [ { service = proxy; } ]
else
  map (route: { inherit (route) hostname service; }) entries ++ [ { service = "http_status:404"; } ]
