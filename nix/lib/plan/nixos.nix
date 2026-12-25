# The NixOS runner's build half: an app's entry in the plan to NixOS options.
# The entry says what to run and everything else here is how this machine
# does it. Reading anything about the app from elsewhere is a bug.
{ lib }:
let
  values = import ./values.nix { inherit lib; };
  inherit (import ../manifest/parts.nix { inherit lib; }) partName;
in
{
  name = "nixos";

  # Every optional field too. The native effects come from the app's own
  # module, which only this machine imports.
  supports = {
    app = [
      "name"
      "icon"
      "folders"
      "files"
      "secrets"
      "runs"
      "addresses"
      "signIn"
      "clients"
      "dashboards"
      "route"
      "native"
      "without"
    ];
    piece = [
      "secret"
      "peer"
      "home"
    ];
    peer = [
      "run"
      "port"
      "gives"
    ];
    folder = [
      "kind"
      "owner"
      "user"
      "group"
    ];
    file = [
      "text"
      "asset"
      "repository"
      "path"
      "rev"
      "hash"
    ];
    secret = [
      "source"
      "variable"
      "restarts"
    ];
    dashboard = [
      "folder"
      "file"
    ];
    run = [
      "image"
      "environment"
      "mounts"
      "secrets"
      "limits"
      "dependsOn"
      "ready"
      "arguments"
      "stopSeconds"
      "waitsFor"
      "waitsForSignIn"
    ];
    ready = [
      "port"
      "path"
    ];
    wait = [
      "run"
      "port"
      "path"
    ];
    mount = [
      "folder"
      "file"
      "target"
      "readOnly"
    ];
    limits = [
      "memoryMb"
      "swapMb"
      "cpus"
      "pids"
    ];
    address = [
      "run"
      "port"
      "health"
      "healthKey"
      "isolated"
      "subnet"
      "metrics"
    ];
    healthKey = [
      "header"
      "scheme"
      "variable"
    ];
    metrics = [
      "path"
      "interval"
    ];
    signIn = [
      "address"
      "description"
      "groups"
      "openGet"
      "open"
      "as"
    ];
    open = [
      "prefixes"
      "paths"
      "headers"
    ];
    as = [
      "header"
      "user"
      "claim"
    ];
    client = [
      "name"
      "description"
      "launch"
      "callbacks"
      "logout"
      "groups"
      "credentials"
      "withoutPkce"
    ];
    credentials = [
      "run"
      "id"
      "secret"
    ];
    route = [
      "address"
      "name"
      "door"
      "who"
      "homeNetwork"
      "mayBePublic"
    ];
    native = (lib.importJSON ../manifest/schema.json).effects;
  };

  render =
    {
      mkRootlessContainer,
      mkDotenvSecret,
      mkSecretRender,
      pkgs,
      # the app's database file, the relay's password: paths
      database,
      mailPassword,
      # run -> every bridge it is on, whoever put it there
      attached,
      # sealed file -> its path once decrypted
      secretPath,
      # where the box keeps what it makes for itself
      machineState,
      # a client -> the picture it has here
      clientLogo,
      # run -> another app's run and port -> its host and port from there
      peer,
      # bridge -> the addresses its proxy calls from
      proxy,
      # app -> folder -> its entry -> where it is on this computer
      placeOf,
      # the site's sealed files, one folder per app
      vault,
      # a file of the catalog entry, by the name the plan gives it
      asset,
      # bridge -> the subnet it has here, else the one asked for
      subnet,
      # app -> the port it answers at once it is opened through the agent's own
      # front (platform/front/)
      front,
    }:
    id: planned:
    let
      # From here on a part goes by its container's name.
      own = partName id;
      renamed = lib.mapAttrs (_: x: if x ? run then x // { run = own x.run; } else x);
      app =
        planned
        // {
          runs = lib.mapAttrs' (
            run: r: lib.nameValuePair (own run) (r // { dependsOn = map own (r.dependsOn or [ ]); })
          ) planned.runs;
          addresses = renamed planned.addresses;
        }
        // lib.optionalAttrs (planned ? clients) {
          clients = lib.mapAttrs (
            _: c:
            c
            // lib.optionalAttrs (c ? credentials) (renamed {
              inherit (c) credentials;
            })
          ) planned.clients;
        };
      several = lib.length (lib.attrNames app.runs) > 1;
      # Opened through the agent's own front: nothing of it is at the proxy.
      moved = front ? ${id};
      routed = app ? route && !moved;
      web = lib.optionalAttrs routed app.addresses.${app.route.address};
      isolated = web.isolated or false;
      door = app.addresses.${app.route.address};
      answersHere = run: moved && door.run == run;
      secrets = app.secrets or { };
      from = source: lib.filterAttrs (_: s: s.source == source) secrets;
      unit = name: "${id}-${name}";
      generated = name: "${machineState}/${id}/${name}.env";
      envFile =
        name:
        {
          entered = secretPath (unit name);
          generated = generated name;
          inherit database;
          mail = "${mailDir}/env";
        }
        .${secrets.${name}.source};
      # Makes the secret or finds it, and stops the run without it.
      madeSecret =
        name:
        lib.getExe (
          pkgs.writeShellApplication {
            name = "${unit name}-is-here";
            runtimeInputs = [
              pkgs.coreutils
              pkgs.gnugrep
              pkgs.openssl
              pkgs.util-linux
            ];
            text = ''
              NAME='${name}'
              FILE=${lib.escapeShellArg (generated name)}
              VARIABLE=${secrets.${name}.variable}
              ${builtins.readFile ./assets/made-secret.sh}
            '';
          }
        );
      mailDir = "/run/${id}-smtp";
      # What a value has in it that is no secret, from this run.
      piece =
        run: p:
        if lib.isString p then
          p
        else if p ? peer then
          let
            at = peer run p.peer;
          in
          {
            inherit (at) host;
            port = toString at.port;
            url = "http://${at.host}:${toString at.port}";
          }
          .${p.peer.gives}
        else
          { proxy = proxy (if isolated then "iso-${id}" else "traefik"); }.${p.home};
      filled = run: value: lib.concatMapStrings (piece run) (values.pieces value);
      isSecret = value: values.secrets value != [ ];
      # What of a run has a secret in it: filled in at its start, in memory.
      secretVariables = run: lib.filterAttrs (_: isSecret) run.environment;
      secretFiles =
        run:
        lib.genAttrs (lib.unique (
          lib.concatMap (
            m: lib.optional (m ? file && isSecret (app.files.${m.file}.text or "")) m.file
          ) run.mounts
        )) (name: app.files.${name}.text);
      late = run: secretVariables run // secretFiles run;
      named = run: lib.unique (lib.concatMap values.secrets (lib.attrValues (late run)));
      valuesOf = name: "/run/${name}/values";
      # Fills them in, and stops the run when a secret is not there.
      namedValues =
        name: run:
        let
          say = p: if p ? secret then secretLine p.secret else "text ${lib.escapeShellArg (piece name p)}";
          secretLine =
            s:
            "secret ${
              lib.escapeShellArgs [
                s
                (envFile s)
                (secrets.${s}.variable or "POSTGRES_PASSWORD")
              ]
            }";
          fill =
            as:
            lib.mapAttrsToList (
              key: value: lib.concatLines (map say (values.pieces value) ++ [ "${as} ${lib.escapeShellArg key}" ])
            );
        in
        lib.getExe (
          pkgs.writeShellApplication {
            name = "${name}-values";
            runtimeInputs = [ pkgs.coreutils ];
            text = ''
              VALUES=${valuesOf name}
              ${builtins.readFile ./assets/named-values.sh}
              ${lib.concatStrings (fill "variable" (secretVariables run) ++ fill "file" (secretFiles run))}
            '';
          }
        );
      # Handed to a run whole, or in one of its values.
      uses = run: lib.unique ((run.secrets or [ ]) ++ named run);
      readers = name: lib.attrNames (lib.filterAttrs (_: r: builtins.elem name (uses r)) app.runs);
      units = name: map (run: "podman-${run}.service") (readers name);
      reads = source: run: lib.any (name: lib.elem run (readers name)) (lib.attrNames (from source));
      # podman, with a small init process for the container.
      withInit =
        run:
        pkgs.writeShellApplication {
          name = "podman";
          runtimeInputs = [
            pkgs.gnugrep
            pkgs.podman
          ];
          text = ''
            IMAGE=${lib.escapeShellArg run.image}
            ARGUMENT=${lib.escapeShellArg (lib.head (run.arguments or [ ] ++ [ "" ]))}
            INITS=${./assets/own-inits}
            ${builtins.readFile ./assets/podman-with-init.sh}
          '';
        };
      stopsIn = run: run.stopSeconds or 30;
      stored = lib.attrNames (from "database");
      mailed = lib.attrNames (from "mail");
      # A proxied app shares the proxy's bridge (so does one that dials
      # another there), one with a database the cluster's. An isolated one is
      # on neither: both come to its own. So does the database of an app in parts,
      # whose every part is on the app's own network (platform/parts/).
      bridges =
        run:
        lib.optional (!isolated && (routed && web.run == run || app.runs.${run} ? waitsFor)) "traefik"
        ++ lib.optional (!isolated && !several && reads "database" run) "app-db"
        ++ lib.optional (scraped run) "monitoring";
      # The run a scrape reaches where no proxy does.
      scraped =
        run: lib.any (a: a ? metrics && a.run == run && !(a ? health)) (lib.attrValues app.addresses);
      gate = app ? signIn && !moved;
      logo = asset app.icon;
      quoted = matcher: map (v: "${matcher}(`${v}`)");
      opened =
        let
          open = app.signIn.open or { };
        in
        lib.concatStringsSep " || " (
          lib.optional (app.signIn.openGet or null != null) "Method(`GET`) && Path(`${app.signIn.openGet}`)"
          ++ quoted "PathPrefix" (open.prefixes or [ ])
          ++ quoted "Path" (open.paths or [ ])
          ++ map (h: "HeaderRegexp(`${h}`, `.+`)") (open.headers or [ ])
        );
      place = name: (placeOf id name app.folders.${name}).path;
      mount =
        run: m:
        if m ? file then
          "${file run m.file app.files.${m.file}}:${m.target}:ro"
        else
          "${place m.folder}:${m.target}${lib.optionalString (m.readOnly or false) ":ro"}";
      file =
        run: name: f:
        if f ? text then
          if isSecret f.text then
            "${valuesOf run}/file-${name}"
          else
            pkgs.writeText "${id}-${name}" (filled run f.text)
        else if f ? repository then
          "${
            pkgs.fetchFromGitHub {
              owner = lib.head (lib.splitString "/" f.repository);
              repo = lib.last (lib.splitString "/" f.repository);
              inherit (f) rev hash;
            }
          }/${f.path}"
        else
          asset f.asset;
      limitFlags =
        limits:
        lib.optional (limits ? memoryMb) "--memory=${toString limits.memoryMb}m"
        ++ lib.optional (limits ? swapMb) "--memory-swap=${toString limits.swapMb}m"
        ++ lib.optional (limits ? cpus) "--cpus=${toString limits.cpus}"
        ++ lib.optional (limits ? pids) "--pids-limit=${toString limits.pids}";
    in
    {
      warnings = lib.mapAttrsToList (need: lost: "${app.name} runs without ${need}. ${lost}") (
        app.without or { }
      );
      # An isolated app gets its private bridge from the publish layer.
      fleet.networkRuns =
        lib.mapAttrs (
          run: _:
          let
            own = bridges run;
            parts = lib.optional several "parts-${id}";
            order = [ id ] ++ lib.optional (isolated && several && web.run == run) "iso-${id}" ++ own ++ parts;
          in
          {
            attachments = lib.mkIf (own != [ ]) own;
            # The first bridge carries the default route. A link named after the
            # app goes first, then its own, then what others attach by name.
            priority = lib.mkIf (lib.length own > 1 || several) (
              order ++ lib.sort lib.lessThan (lib.subtractLists order (attached run))
            );
          }
        ) app.runs
        // lib.optionalAttrs (isolated && !several && stored != [ ]) {
          pg.attachments = lib.mkBefore [ "iso-${id}" ];
        };
      fleet.appParts.${id} = {
        database = stored != [ ];
        parts = lib.mapAttrs (_: r: {
          inherit (r) dependsOn;
          ready = r.ready or null;
        }) app.runs;
      };
      fleet.sso.discoveryConsumers = lib.attrNames (
        lib.filterAttrs (_: r: r.waitsForSignIn or false) app.runs
      );
      fleet.appDatabases = lib.optionalAttrs (stored != [ ]) {
        ${id}.consumers = lib.concatMap readers stored;
      };
      fleet.prometheusScrapes = map (
        a:
        {
          job_name = id;
          static_configs = [ { targets = [ "${a.run}:${toString a.port}" ]; } ];
        }
        // lib.optionalAttrs (a.metrics.path != "/metrics") { metrics_path = a.metrics.path; }
        // lib.optionalAttrs (a.metrics ? interval) { scrape_interval = a.metrics.interval; }
      ) (lib.filter (a: a ? metrics) (lib.attrValues app.addresses));
      fleet.grafanaDashboardsByFolder = lib.mapAttrs' (
        name: d: lib.nameValuePair d.folder { ${name} = builtins.readFile (asset d.file); }
      ) (app.dashboards or { });
      # Its own alone: another app's are that app's to make, and a person's
      # are never made or re-owned.
      fleet.statePaths = lib.mapAttrs' (
        name: f:
        lib.nameValuePair (place name) (
          lib.optionalAttrs (f.user or 0 != 0) { uid = f.user; }
          // lib.optionalAttrs (f ? group) { gid = f.group; }
        )
      ) (lib.filterAttrs (_: f: f.owner == id) app.folders);
      # The subnet the bridge was made with: an existing one keeps its address.
      fleet.bridgeSubnets = lib.optionalAttrs (web ? subnet) {
        "iso-${id}" = lib.mkDefault (subnet "iso-${id}" web.subnet);
      };
      fleet.webApps = lib.optionalAttrs routed {
        ${id} = {
          sitePolicy = lib.mkIf (app.route.mayBePublic or false) {
            ownLogin = false;
            boxLogin = true;
            allowPublic = true;
          };
          exposeRemotely = lib.mkIf (app.route.who or "devices" != "devices") true;
          authBypassRule = lib.mkIf (opened != "") opened;
          authHeaders = lib.optionalAttrs (app.signIn.as or null != null) {
            ${app.signIn.as.header} = app.signIn.as.user or "{{ .claims.${app.signIn.as.claim} }}";
          };
          hostname = lib.mkIf (app.route ? door) (lib.mkDefault app.route.name);
          # The prober fills the variable in; the key is never in the store.
          healthHeaders = lib.mkIf (web ? healthKey) {
            ${web.healthKey.header} =
              lib.optionalString (web.healthKey ? scheme) "${web.healthKey.scheme} "
              + "\${${web.healthKey.variable}}";
          };
          serviceName = web.run;
          inherit (web) port;
          healthPath = web.health;
          isolated = lib.mkIf isolated true;
          auth = lib.mkIf gate "oidc";
          authGroups = lib.mkIf gate app.signIn.groups;
        };
      };
      fleet.ssoClients =
        lib.optionalAttrs gate {
          ${id} = {
            displayName = app.name;
            inherit (app.signIn) description;
            logo = lib.mkIf (builtins.pathExists logo) logo;
          };
        }
        // lib.mapAttrs (_: c: {
          displayName = c.name;
          inherit (c) description;
          launchURL = lib.mkIf (c ? launch) c.launch;
          callbackURLs = c.callbacks;
          logoutCallbackURLs = c.logout or [ ];
          pkce = lib.mkIf (c.withoutPkce or false) false;
          allowedGroups = lib.mkIf (c ? groups) c.groups;
          # Beside the gate's client it is the same app, with the same picture.
          logo = lib.mkIf gate (clientLogo id);
          consumers = lib.mkIf (c ? credentials) [ c.credentials.run ];
          consumerEnv = removeAttrs (c.credentials or { }) [ "run" ];
        }) (app.clients or { });
      # `<app>-<name>` is the site's sealed file `<app>/<name>.sops`.
      sops.secrets = lib.mapAttrs' (
        name: s:
        lib.nameValuePair (unit name) (
          mkDotenvSecret (vault + "/${id}/${name}.sops")
          # A value it is part of is made at the start, so a new one needs one.
          //
            lib.optionalAttrs
              (s.restarts or false || lib.any (r: lib.elem name (named r)) (lib.attrValues app.runs))
              {
                restartUnits = units name;
              }
        )
      ) (from "entered");
      systemd.services =
        lib.optionalAttrs (mailed != [ ]) (
          let
            name = lib.head mailed;
            inherit (secrets.${name}) variable;
            render = "${id}-smtp-env";
          in
          {
            ${render} = mkSecretRender {
              description = "Render ${variable} from the shared mail relay secret";
              gates = units name;
              dir = mailDir;
              file = envFile name;
              prep = "${variable}=$(cat ${mailPassword})";
              content = "${variable}=\$${variable}";
            };
          }
        )
        // lib.mapAttrs' (
          name: run:
          let
            first =
              lib.optional (answersHere name) "daedalus-front-guard.service"
              ++ lib.optional (reads "mail" name) "${id}-smtp-env.service"
              ++ lib.optional (run ? waitsFor) "podman-${run.waitsFor.run}.service";
            made = lib.filter (s: secrets.${s}.source == "generated") (uses run);
            fills = late run != { };
          in
          lib.nameValuePair "podman-${name}" {
            after = first;
            wants = first;
            requires = lib.mkIf (answersHere name) [ "daedalus-front-guard.service" ];
            path = lib.mkBefore [ (withInit run) ];
            # Past the container's own time, or systemd would cut it short.
            serviceConfig.TimeoutStopSec = lib.mkIf (stopsIn run > 90) (lib.mkForce (stopsIn run + 30));
            # Without a secret that was made it tries again until it is back,
            # as an app does whose disk is away (platform/podman.nix).
            unitConfig = lib.mkIf (made != [ ] || fills) { StartLimitIntervalSec = lib.mkForce 0; };
            preStart = lib.mkMerge [
              (lib.mkIf (made != [ ] || fills) (
                lib.mkBefore (
                  lib.concatStringsSep "\n" (map madeSecret made ++ lib.optional fills (namedValues name run))
                )
              ))
              # Started is not answering: asked from inside the other container,
              # two minutes at most, so one that is down cannot hold up a boot.
              (lib.mkIf (run ? waitsFor) ''
                for _ in $(seq 1 60); do
                  ${pkgs.podman}/bin/podman exec ${run.waitsFor.run} wget -q -O- \
                    http://localhost:${toString run.waitsFor.port}${run.waitsFor.path} >/dev/null 2>&1 && exit 0
                  sleep 2
                done
                exit 0
              '')
            ];
          }
        ) app.runs;
      virtualisation.oci-containers.containers = lib.mapAttrs (
        name: run:
        mkRootlessContainer {
          inherit (run) image;
          ports = lib.optional (answersHere name) "127.0.0.1:${toString front.${id}}:${toString door.port}";
          environment = lib.mapAttrs (_: filled name) (
            removeAttrs run.environment (lib.attrNames (secretVariables run))
          );
          volumes = map (mount name) run.mounts;
          # After what the platform and the site add, so the app's own win.
          environmentFiles = lib.mkAfter (
            map envFile (run.secrets or [ ]) ++ lib.optional (secretVariables run != { }) "${valuesOf name}/env"
          );
          cmd = run.arguments or [ ];
          # What every app gets, unasked: a gigabyte of shared memory at most,
          # and time to finish.
          extraOptions = limitFlags (run.limits or { }) ++ [
            "--shm-size=1g"
            "--stop-timeout=${toString (stopsIn run)}"
          ];
        }
      ) app.runs;
    };
}
