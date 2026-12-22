{
  description = "daedalus — a control plane you import into your own NixOS config";

  # The MODULES take nothing from these inputs. The host picks the nixpkgs they
  # are evaluated against, imports sops-nix beside them, and hands in
  # `nixpkgs-unstable` where a module asks for it (specialArgs): an engine that
  # evaluated against its own nixpkgs would be a second opinion about the
  # system it is a guest in.
  #
  # The inputs exist for the repo's own tooling — `nix fmt` and `nix flake
  # check` — and a host should make both follow its own
  # (`inputs.daedalus.inputs.nixpkgs.follows = "nixpkgs"`), so importing the
  # engine adds nothing to its lock file.
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";
    treefmt-nix = {
      url = "github:numtide/treefmt-nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # For the checks ONLY: each test host imports sops-nix beside the engine
    # and hands in `nixpkgs-unstable`, as any host does. No module reads
    # either from here. A host follows both too
    # (`inputs.daedalus.inputs.sops-nix.follows = "sops-nix"`, and the same for
    # `nixpkgs-unstable`).
    nixpkgs-unstable.url = "github:NixOS/nixpkgs/nixos-unstable";
    sops-nix = {
      url = "github:Mic92/sops-nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      treefmt-nix,
      sops-nix,
      nixpkgs-unstable,
    }:
    let
      root = ./nix;

      # One system today: the formatter and its check are developer tooling,
      # and the engine's only box is x86_64. The modules are system-agnostic.
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};

      # nixfmt, statix, deadnix — the settings the host's configuration uses
      # too, so a file lints the same in either repo.
      treefmtEval = treefmt-nix.lib.evalModule pkgs {
        projectRootFile = "flake.nix";
        programs.nixfmt.enable = true;
        programs.statix.enable = true;
        programs.deadnix = {
          enable = true;
          no-lambda-pattern-names = true;
          no-lambda-arg = true;
        };
      };

      platformModules = [
        "apply/apply.nix"
        "apps-options.nix"
        "autoupgrade/autoupgrade.nix"
        "backup.nix"
        "census/census.nix"
        "claude-code/claude-code.nix"
        "claude/claude.nix"
        "config-bundle.nix"
        "ddclient/ddclient.nix"
        "export.nix"
        "git/git.nix"
        "hc-ping/hc-ping.nix"
        "identity.nix"
        "isolation.nix"
        "machine-state.nix"
        "mail/mail.nix"
        "nodes.nix"
        "operator.nix"
        "podman-prune.nix"
        "podman.nix"
        "publishing-options.nix"
        "service-contracts.nix"
        "inbound.nix"
        "publishing.nix"
        "site.nix"
        "smartd.nix"
        "sops.nix"
        "storage.nix"
        "upgrade-guard/upgrade-guard.nix"
        "zfs.nix"
      ];

      daedalusModules = [
        "access.nix"
        "actions-grant.nix"
        "build-agent.nix"
        "builder.nix"
        "claude-logs.nix"
        "container.nix"
        "controller.nix"
        "daedalus-github.nix"
        "daedalus-runners.nix"
        "daedalus-deploy.nix"
        "daedalus-nodes.nix"
        "daedalus-site.nix"
        "daedalus-snapshots.nix"
        "daedalus-verbs.nix"
        "daedalus.nix"
        "dashboard-keys.nix"
        "deploy-reader.nix"
        "dispatch.nix"
        "engine-update.nix"
        "mcp-tokens.nix"
        "modules-reader.nix"
        "network-view.nix"
        "railpack.nix"
        "recovery.nix"
        "root-helper.nix"
        "session-host.nix"
        "switch-quiet.nix"
        "updates-plan.nix"
        "version-update.nix"
      ];

      # Keep core and catalog at the original nesting depth.
      discover = import ./nix/lib/manifest/discover.nix { inherit (nixpkgs) lib; };
      catalog = discover [ ./nix/modules ];

      # A test host under nix/tests/, given what any host gives the engine:
      # sops-nix beside it and `nixpkgs-unstable` as a specialArg.
      mkTestHost =
        dir:
        import dir {
          inherit
            nixpkgs
            nixpkgs-unstable
            sops-nix
            system
            ;
          engine = self;
        };
    in
    {
      # `nix/` as a path, for a host that still keeps stacks of its own and
      # needs the shared libraries: `import (enginePath + "/platform/lib/…")`.
      # Hand it to modules through `specialArgs.enginePath` — several stacks
      # import a library at module-import time, where `_module.args` cannot
      # reach.
      lib.path = root;
      lib.moduleInventory = import ./nix/lib/manifest/inventory.nix { inherit (nixpkgs) lib; };
      lib.checkAppWorkloads = import ./nix/lib/manifest/coverage.nix { inherit (nixpkgs) lib; };
      lib.mkHost = import ./nix/lib/mk-host.nix {
        engine = self;
        inherit nixpkgs nixpkgs-unstable sops-nix;
      };
      lib.hostFormatting = treefmtEval.config.build.check;

      formatter.${system} = treefmtEval.config.build.wrapper;

      # A VM test, run by hand (never a check: no VM builds in CI) — the
      # container unit shape under this nixpkgs (nix/tests/container-unit-vm).
      #
      # The two Rust binaries the box runs, as the modules build them
      # (nix/pkgs/): the controller and root helper, and the session host.
      packages.${system} = {
        vmtest-container-unit = import ./nix/tests/container-unit-vm { inherit pkgs; };
        vmtest-fence = import ./nix/tests/fence-vm { inherit pkgs; };
        vmtest-wg-dns = import ./nix/tests/wg-dns-vm.nix { inherit pkgs; };
        vmtest-observe = import ./nix/tests/observe-vm.nix { inherit pkgs; };
        vmtest-exit-move = import ./nix/tests/exit-move-vm.nix { inherit pkgs; };
        vmtest-exit = import ./nix/tests/exit-vm { inherit pkgs; };
        daedalus-agent = pkgs.callPackage ./nix/pkgs/daedalus-agent.nix { };
        session-host = pkgs.callPackage ./nix/pkgs/session-host.nix { };
      };

      checks.${system} = {
        history-capture = import ./nix/tests/history-capture.nix { inherit pkgs; };
        host-helper =
          let
            host = self.lib.mkHost {
              hostName = "box";
              hardware = ./example-host/hardware-configuration.nix;
              site = ./example-host/site;
              modules = ./nix/tests/mk-host/modules;
              custom = ./nix/tests/mk-host/custom;
              extraModules = [ ./example-host/configuration.nix ];
            };
          in
          assert host.config.environment.variables.HOST_FIXTURE == "loaded";
          assert host.config.environment.variables.HOST_PRIORITY == "owner";
          builtins.seq host.config.system.build.toplevel.drvPath (pkgs.writeText "host-helper" "ok");
        image-lock = import ./nix/tests/image-lock.nix { inherit pkgs; };
        storage-policy = import ./nix/tests/storage-policy.nix { inherit pkgs; };
        network-groups = import ./nix/tests/network-groups.nix { inherit pkgs; };
        bridge-audit = pkgs.runCommand "bridge-audit" {
          nativeBuildInputs = [ pkgs.jq ];
          audit = ./nix/platform/lib/bridge-audit.jq;
        } "bash ${./nix/tests/bridge-audit.sh} && touch $out";
        network-runs = import ./nix/tests/network-runs.nix { inherit pkgs; };
        http-policy = import ./nix/tests/http-policy.nix { inherit pkgs; };
        http-paths = import ./nix/tests/http-paths.nix { inherit pkgs; };
        workload-policy = import ./nix/tests/workload-policy.nix {
          inherit pkgs;
          host = mkTestHost ./nix/tests/example-host;
        };
        exit-placement = import ./nix/tests/exit-placement.nix { inherit pkgs; };
        network-allocations = import ./nix/tests/allocations.nix { inherit pkgs; };
        inbound-sockets = import ./nix/tests/inbound.nix { inherit pkgs nixpkgs system; };
        namespace-fence = import ./nix/tests/fence.nix { inherit pkgs; };
        tunnel-ingress = import ./nix/tests/tunnel-ingress.nix { inherit pkgs; };
        manifest = import ./nix/tests/manifest.nix { inherit pkgs; };
        module-policy = import ./nix/tests/module-policy.nix { inherit pkgs; };
        node-bindings = import ./nix/tests/node-bindings.nix { inherit pkgs; };
        formatting = treefmtEval.config.build.check self;

        # example-host/ — a stranger's smallest host — EVALUATED as written:
        # forcing the toplevel drvPath instantiates the whole system, so every
        # option the engine reads must be declared by the engine and every
        # assertion must hold. Nothing is built. See
        # nix/tests/example-host/default.nix.
        #
        # Its site/ is also the sample of the app↔nix file formats (the app's
        # vitest reads the same files): site.json and nodes.json are read by
        # platform/site.nix in that evaluation, and every apps.json entry is
        # mapped and forced through registry-lib.nix here, since the host
        # evaluation alone forces only the fields some module reads. Both
        # samples must stay populated, or they would prove nothing.
        example-host =
          let
            inherit (nixpkgs) lib;
            host = mkTestHost ./nix/tests/example-host;
            registryLib = import ./nix/platform/lib/registry-lib.nix { inherit lib; };
            appsDoc = builtins.fromJSON (builtins.readFile ./example-host/site/apps.json);
            apps =
              if !(lib.elem appsDoc.schemaVersion registryLib.acceptedSchemaVersions) then
                throw "example-host/site/apps.json declares schemaVersion ${toString appsDoc.schemaVersion}; registry-lib.nix accepts ${builtins.toJSON registryLib.acceptedSchemaVersions}"
              else if appsDoc.apps == { } then
                throw "example-host/site/apps.json has no apps; the sample must carry one"
              else
                lib.mapAttrs (_: registryLib.mkApp) appsDoc.apps;
          in
          assert
            host.config.fleet.nodes != [ ]
            || throw "example-host/site/nodes.json has no nodes; the sample must carry one";
          pkgs.runCommand "example-host-evaluates" { } (
            builtins.deepSeq apps (builtins.seq host.config.system.build.toplevel.drvPath "touch $out")
          );

        # The example host with every leaf of the catalog switched on as well:
        # the whole catalog evaluates on one host (nix/tests/all-modules).
        all-modules =
          let
            host = mkTestHost ./nix/tests/all-modules;
            inventory = self.lib.moduleInventory host;
          in
          assert inventory.missing == [ ];
          assert inventory.modules.daedalus.runs ? daedalus-metrics;
          assert self.lib.checkAppWorkloads host;
          # The declared calls (leaves.nix) reach the table, with their
          # services' addresses.
          assert
            host.config.fleet.daedalus.callsTable.services."grocy.grocy".address == "grocy:80"
            && host.config.fleet.daedalus.callsTable.calls.metube ? history
            || throw "the declared calls are not in the modules reader's table";
          # With the legacy sign-in off the controller checks the shotter's reader
          # token itself (6.10.1); before, it is not handed the file.
          assert
            let
              told =
                h:
                builtins.any (nixpkgs.lib.hasPrefix "DAEDALUS_READER_TOKEN_FILE=") h.config.systemd.services.daedalus-controller.serviceConfig.Environment;
              sole = host.extendModules {
                modules = [
                  {
                    fleet.daedalus.browserSignIn = nixpkgs.lib.mkForce "only";
                    fleet.daedalus.dispatch."shell.login_shell" = "rust";
                  }
                ];
              };
            in
            told sole && !(told host);
          assert builtins.deepSeq inventory true;
          pkgs.runCommand "all-modules-evaluate" { } (
            builtins.seq host.config.system.build.toplevel.drvPath "touch $out"
          );

        # The example host with the catalog off but for what the control plane
        # needs (nix/tests/daedalus-minimal): the control plane and the
        # platform evaluate without the rest of the spine.
        daedalus-minimal =
          let
            host = mkTestHost ./nix/tests/daedalus-minimal;
            # A local controller can select readers on a machine without
            # monitoring.
            unmonitored =
              (host.extendModules {
                modules = [
                  {
                    fleet.daedalus = {
                      source = "local";
                      privateWeb = true;
                      # In place of the example's site/dispatch.json.
                      dispatch = nixpkgs.lib.mkForce {
                        "network.proxy.daily" = "rust";
                        "viewer.loki" = "rust";
                        "diagnostics.search.loki" = "rust";
                        "diagnostics.errors.loki" = "rust";
                        "roles.list" = "both";
                      };
                    };
                  }
                ];
              }).config;
            env = unmonitored.systemd.services.daedalus-controller.serviceConfig.Environment;
            refusing =
              (host.extendModules {
                modules = [
                  {
                    fleet.daedalus.dispatch = nixpkgs.lib.mkForce {
                      # Its app handler is gone (6.5.6): no way back to it.
                      "apply" = "node";
                      # Known to the catalog, its module off here: inactive.
                      "gaming.factorio.metrics" = "rust";
                      "identity.login" = "rust";
                      # The app serves no MCP (6.9.5): a tool left beside it.
                      "mcp.engine.update" = "both";
                      "nope.nope" = "node";
                      # A phone route with no handler (the diagnostic reads stay the
                      # app's door), and a phone write beside the app.
                      "phone.logs.search" = "rust";
                      "phone.machine.command" = "both";
                      "settings.timezones" = "rust";
                      # The login page's read beside the app, which `only` never asks.
                      "shell.login_shell" = "both";
                      # Its app handler is gone (6.1.6): no rollback to it.
                      "t3code.t3_restart_confirm" = "both";
                      # The module boards' reader is gone from the app (6.10.1).
                      "tab.read" = "node";
                      # A board tab the catalog does not have.
                      "tab.read.system.nothing" = "rust";
                      "tab.read.system.updates" = "both";
                      # Its app handler is gone (6.7.7): no way back to it.
                      "updates.image_update_status" = "both";
                      "viewer.loki" = "both";
                    };
                  }
                ];
              }).config;
            # The legacy panel sign-in beside the controller's, with the login
            # page's read already moved.
            alongside =
              (host.extendModules {
                modules = [
                  {
                    fleet.daedalus = {
                      browserSignIn = nixpkgs.lib.mkForce "alongside";
                      dispatch = nixpkgs.lib.mkForce {
                        "shell.login_shell" = "rust";
                      };
                    };
                  }
                ];
              }).config;
            dispatchEnv = builtins.filter (nixpkgs.lib.hasPrefix ''"DAEDALUS_DISPATCH='') env;
            # The two Updates reads moved to Rust: their feed reader joins,
            # with its socket as its one mount, on the default network.
            feeds =
              (host.extendModules {
                modules = [
                  {
                    fleet.daedalus = {
                      source = "local";
                      privateWeb = true;
                      dispatch = nixpkgs.lib.mkForce {
                        "updates.changelog" = "rust";
                        "updates.nixos_release" = "rust";
                      };
                    };
                  }
                ];
              }).config;
            feedsEnv = feeds.systemd.services.daedalus-controller.serviceConfig.Environment;
            reader = feeds.virtualisation.oci-containers.containers.daedalus-feeds;
          in
          assert builtins.elem
            (builtins.toJSON "DAEDALUS_DISPATCH={\"updates.changelog\":\"rust\",\"updates.nixos_release\":\"rust\"}")
            feedsEnv;
          assert builtins.elem "DAEDALUS_FEED_SOCKET=/run/daedalus-feeds-ipc/feed.sock" feedsEnv;
          assert builtins.elem "DAEDALUS_FEEDS_UID=164003" feedsEnv;
          assert reader.user == "64004:64004";
          assert builtins.any (nixpkgs.lib.hasPrefix "DAEDALUS_CONTROLLER_IMAGE_LABELS=") feedsEnv;
          assert reader.cmd == [ "--feed-reader" ];
          # The socket directory, and the release bindings the box's modules
          # declare (a store file, read-only).
          assert builtins.head reader.volumes == "/run/daedalus-feeds-ipc:/run/feeds:rw";
          assert builtins.length reader.volumes == 2;
          assert nixpkgs.lib.hasSuffix "-module-releases.json:/run/releases.json:ro" (
            builtins.elemAt reader.volumes 1
          );
          assert reader.environment.DAEDALUS_RELEASES == "/run/releases.json";
          assert
            builtins.attrNames reader.environment == [
              "DAEDALUS_RELEASES"
              "TZ"
            ];
          assert reader.environmentFiles == [ ];
          assert feeds.fleet.networkRuns.daedalus-feeds.attachments == [ ];
          assert builtins.elem "daedalus-feeds" feeds.fleet.logStacks.daedalus;
          # The tabs' release feeds are the controller's alone behind the private
          # UI (6.2.4, rust-inputs.json): the feed reader joins without monitoring.
          assert unmonitored.virtualisation.oci-containers.containers ? daedalus-feeds;
          assert builtins.elem "DAEDALUS_FEED_SOCKET=/run/daedalus-feeds-ipc/feed.sock" env;
          assert !unmonitored.fleet.modules.monitoring.enable;
          # The whole table, one variable, as the controller parses it.
          assert
            map builtins.fromJSON dispatchEnv == [
              ''DAEDALUS_DISPATCH={"diagnostics.errors.loki":"rust","diagnostics.search.loki":"rust","network.proxy.daily":"rust","roles.list":"both","viewer.loki":"rust"}''
            ];
          # The example's sample evaluates: its one row is `rust`, the only owner
          # of an operation whose app handler is gone, and every such operation
          # it leaves out is `rust` too; anything else it omits stays the app's.
          # The login page's read beside it: `only` needs it in Rust (6.4.5).
          assert
            host.config.fleet.daedalus.dispatch == {
              "settings.timezones" = "rust";
              "shell.login_shell" = "rust";
            };
          assert builtins.all (id: host.config.fleet.daedalus.dispatchOwners.${id} == "rust") (
            builtins.fromJSON (builtins.readFile ./agent/controller-core/catalog/rust-browser.json)
          );
          assert host.config.fleet.daedalus.dispatchOwners.apply == "rust";
          assert !(host.config.fleet.daedalus.dispatchOwners ? "roles.list");
          # What the engine cannot serve is refused, each id by its path.
          assert
            map (a: a.message) (builtins.filter (a: !a.assertion) refusing.assertions) == [
              "site/dispatch.json operations.apply: the app no longer serves this operation: rust is its only owner."
              "site/dispatch.json operations.identity.login: a sign-in operation stays with the app."
              "site/dispatch.json operations.mcp.engine.update: the app no longer serves MCP (6.9.5): rust is its only owner."
              "site/dispatch.json operations.nope.nope: unknown operation: neither a browser operation, an MCP tool (mcp.<tool>), a phone operation (phone.<operation>) nor an input in agent/controller-core/catalog/inputs.json."
              "site/dispatch.json operations.phone.logs.search: has no Rust phone handler (agent/controller-core/catalog/rust-phone.json)."
              "site/dispatch.json operations.phone.machine.command: only a read route can run beside the app: a write would run twice."
              "site/dispatch.json operations.shell.login_shell: the login page's read moves only to rust: with the legacy sign-in off the app is not asked."
              "site/dispatch.json operations.t3code.t3_restart_confirm: the app no longer serves this operation: rust is its only owner."
              "site/dispatch.json operations.tab.read: the app no longer serves this operation: rust is its only owner."
              "site/dispatch.json operations.tab.read.system.nothing: has no Rust board (agent/controller-core/catalog/rust-tabs.json)."
              "site/dispatch.json operations.tab.read.system.updates: the app no longer serves this operation: rust is its only owner."
              "site/dispatch.json operations.updates.image_update_status: the app no longer serves this operation: rust is its only owner."
              "site/dispatch.json operations.viewer.loki: the app no longer reads this input (6.0.5): rust is its only owner."
              "fleet.daedalus.browserSignIn = \"only\" needs site/dispatch.json operations.\"shell.login_shell\" = \"rust\": with the legacy panel sign-in off only the controller answers the login page's read to a visitor."
            ];
          assert
            map (a: a.message) (builtins.filter (a: !a.assertion) alongside.assertions) == [
              "site/dispatch.json operations.shell.login_shell: the login page's read moves only with the legacy panel sign-in off (fleet.daedalus.browserSignIn = \"only\", wave 6.4.5)."
            ];
          # An input whose module is off is kept, warned about and flagged, never refused.
          assert builtins.elem
            "site/dispatch.json operations.gaming.factorio.metrics: no enabled module provides this input; it stays in the file, inactive, until one does."
            refusing.warnings;
          assert
            refusing.systemd.services.daedalus-controller.environment.DAEDALUS_DISPATCH_INACTIVE
            == ''["gaming.factorio.metrics"]'';
          # The file's form: header, field, values, duplicates, order.
          assert
            let
              read = import ./nix/platform/lib/dispatch-lib.nix { inherit (nixpkgs) lib; };
              ok = source: (builtins.tryEval (builtins.deepSeq (read source) true)).success;
              doc = body: ''{"managedBy":"daedalus","version":1,'' + "\n" + body + "\n";
            in
            ok (doc ''"operations":{"a.b":"rust","c.d":"node"}}'')
            && read (doc ''"operations":{"a.b":"both"}}'') == { "a.b" = "both"; }
            && builtins.all (source: !(ok source)) [
              (doc ''"operations":{"c.d":"node","a.b":"rust"}}'')
              (doc ''"operations":{"a.b":"rust","a.b":"node"}}'')
              (doc ''"operations":{"a.b":"later"}}'')
              (doc ''"operations":{"a..b":"rust"}}'')
              (doc ''"operations":{},"extra":1}'')
              ''{"managedBy":"daedalus","version":1,"operations":{}}''
              (''{"version":1,"managedBy":"daedalus","operations":{}}'' + "\n")
            ];
          # The proxy's own reads are the controller's alone (6.1.6,
          # rust-inputs.json): the metrics reader joins for Traefik's API
          # without monitoring, and the Prometheus and Loki inputs stay disabled.
          assert unmonitored.virtualisation.oci-containers.containers ? daedalus-metrics;
          assert builtins.elem "DAEDALUS_TRAEFIK_SOCKET=/run/daedalus-metrics-ipc/metrics.sock" env;
          assert builtins.all (name: builtins.elem ("DAEDALUS_" + name + "_SOCKET=disabled") env) [
            "DAILY"
            "VIEWER"
            "LOG_SEARCH"
            "ERROR_SUMMARY"
          ];
          pkgs.runCommand "daedalus-minimal-evaluates" { } (
            builtins.seq host.config.system.build.toplevel.drvPath "touch $out"
          );

        # The host agents' scripts, BUILT — the one check that builds anything:
        # writeShellApplication runs shellcheck over each script mkAgent
        # assembles from nix/stacks/daedalus/host/*.sh (and the apps deploy
        # script), and only a build runs it. The scripts are found where a box
        # finds them, in the Exec lines of the `daedalus-*` and `app-*-deploy`
        # units of the example host with the builder on (nix/tests/agent-scripts),
        # and only the scripts are built: the names below never match the agent's
        # Rust package (a version in its name) or a rendered file (a dot). Their
        # runtime inputs are nixpkgs' and come from the binary cache.
        agent-scripts =
          let
            inherit (nixpkgs) lib;
            host = mkTestHost ./nix/tests/agent-scripts;
            units = lib.filterAttrs (
              name: _: lib.hasPrefix "daedalus-" name || builtins.match "app-.*-deploy" name != null
            ) host.config.systemd.services;
            execs = lib.concatMap (
              unit:
              lib.concatMap (k: lib.toList (unit.serviceConfig.${k} or [ ])) [
                "ExecStartPre"
                "ExecStart"
                "ExecStartPost"
                "ExecStopPost"
              ]
            ) (lib.attrValues units);
            drvs = lib.unique (lib.concatMap (e: lib.attrNames (builtins.getContext (toString e))) execs);
            scripts = lib.filter (
              d: builtins.match "/nix/store/[^-]+-(daedalus-[a-z-]+|app-[a-z0-9-]+-deploy)\\.drv" d != null
            ) drvs;
            built = lib.concatMapStrings (d: builtins.appendContext "" { ${d}.outputs = [ "out" ]; }) scripts;
          in
          assert
            lib.length scripts > 30
            || throw "agent-scripts found only ${toString (lib.length scripts)} scripts";
          pkgs.runCommand "agent-scripts" { } "${built}touch $out";

        # The root helper's verb table (nix/stacks/daedalus/root-helper.nix): the example host carries `reboot` and `workspace-clone`
        # with every assertion holding, and a verb whose unit the evaluation
        # can see is wrong is refused, naming itself. The table's own rules —
        # names, selector values, patterns, caps — are the helper's
        # (`Table::check`, tested in agent/src/controller/root), run on the rendered
        # table at build time by `root-helper --check-table`; evaluation no
        # longer mirrors them.
        root-verbs =
          let
            inherit (nixpkgs) lib;
            host = mkTestHost ./nix/tests/example-host;
            failing =
              extra:
              map (a: a.message) (
                lib.filter (a: !a.assertion) (host.extendModules { modules = [ extra ]; }).config.assertions
              );
            refused =
              name: verb:
              lib.any (lib.hasInfix "rootVerbs.${name}:") (failing {
                fleet.daedalus.rootVerbs.${name} = {
                  description = "a test";
                  timeoutSec = 5;
                }
                // verb;
              })
              || throw "fleet.daedalus.rootVerbs.${name} should have been refused";
          in
          assert host.config.fleet.daedalus.rootVerbs ? reboot || throw "the example host has no reboot verb";
          assert
            host.config.fleet.daedalus.rootVerbs ? workspace-clone
            || throw "the example host has no workspace-clone verb";
          assert failing { } == [ ] || throw "the example host fails: ${toString (failing { })}";
          # A unit that does not exist, one a path unit starts too, a
          # template instance with no template, and one whose template is not
          # a oneshot.
          assert refused "nope" { unit = "no-such-unit.service"; };
          assert refused "sync" { unit = "daedalus-workspace-sync.service"; };
          assert refused "tpl" {
            unit = "no-such-template@{app}.service";
            selectors.app = [ "a" ];
          };
          assert refused "notoneshot" {
            unit = "daedalus-root@{app}.service";
            selectors.app = [ "a" ];
          };
          pkgs.runCommand "root-verbs" { } "touch $out";

        # The root verbs' git and rollback behaviour, RUN against temp
        # repositories with nixos-rebuild, curl and gpg stubbed: no network,
        # no root (nix/tests/host-scripts).
        host-scripts = import ./nix/tests/host-scripts { inherit pkgs; };
      };

      # `nix flake init -t github:daedalus-sh/daedalus#config`: the
      # example host this flake's checks evaluate, as a starting point — every
      # value in it is a documentation value to replace (its files say which).
      templates.config = {
        path = ./example-host;
        description = "A NixOS host run by daedalus: the engine as a flake input, and the definitions a host brings";
      };

      # ONE module, the whole engine: the platform (the base every stack rides
      # on, no switches), the control plane behind `fleet.modules.daedalus.enable`,
      # and the catalog, every stack off until the host switches it on. Not
      # three exports: the control plane defines options only catalog modules
      # declare, so no part evaluates without the others.
      #
      # Three nested groups, in this order: the module system merges list-typed
      # options in an order that depends on nesting, so flattening them into
      # one list would reorder every host's units.
      nixosModules.default = {
        imports = [
          { imports = map (m: root + "/platform/${m}") platformModules; }
          { imports = map (m: root + "/stacks/daedalus/${m}") daedalusModules; }
          { inherit (catalog) imports; }
          ./nix/lib/manifest/selection.nix
          {
            fleet.moduleDefinitions = builtins.mapAttrs (_: entry: entry.manifest) (
              import ./nix/lib/manifest/catalog.nix { inherit (nixpkgs) lib; } [
                ./nix/modules
                ./nix/stacks
              ]
            );
          }
        ];
      };
    };
}
