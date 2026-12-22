# The deploy platform (daedalus-lib.nix `directHook`: the webhook, the builds
# and the deploys) stays on without a database of the control plane's own.
# A condition that turned it off would evaluate clean and take the webhook's
# container, its route and the scheduler away in silence.
{ host }:
let
  c =
    (host.extendModules {
      modules = [ { fleet.daedalus.deployReporter.enable = true; } ];
    }).config;
in
assert !(c.fleet.appDatabases ? daedalus) || throw "the control plane declares a Postgres database";
assert
  c.virtualisation.oci-containers.containers ? daedalus-webhook
  || throw "the webhook container is gone";
assert c.fleet.httpPaths ? hooks-github || throw "the webhook has no route";
assert c.fleet.cloudflareRoutes ? daedalus-hooks || throw "the webhook has no public hostname";
# Made beside the controller's scheduler settings (daedalus-deploy.nix), which
# read the site's vault policy: the example host has none.
assert c.users.groups ? daedalus-site-read || throw "the controller runs no builds and no deploys";
true
