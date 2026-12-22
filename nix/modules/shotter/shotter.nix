# shotter — the box's standing headless-browser lab, and the standard way any
# agent session verifies a web UI from this GUI-less machine.
#
# WHAT IT IS. A pinned Playwright+Chromium image built locally at rebuild, a
# host CLI (`shot`), and a permanent run archive under
# <stateRoot>/shotter/runs/. There is deliberately NO resident container: a
# Chromium held open for weeks is a memory leak with a process tree, and each
# run wants a cold, reproducible browser anyway. What is permanent is the
# CAPABILITY — image, CLI and archive all declared here — not a daemon.
#
# THE FLOW (also `shot help`):
#   shot quick https://app.example.org/        one URL → sliced screenshots
#   shot run ./driver.mjs my-label              scripted flow (login, click…)
#   shot daedalus quick /settings               the control plane, under its gate
#   shot show [id] · shot dir [id] · shot ls    read a run back
#   shot stats · shot prune                     archive upkeep
#
# Each run directory is the agent-shaped contract (see assets/runner.mjs):
# NN-*.png viewport slices + events.json (console errors, page errors, failed
# requests, ≥400 responses) + summary.json + log.txt. EVENTS OUTRANK PIXELS —
# a page can screenshot perfectly over a broken stylesheet 404 (a Tailwind
# `source(none)` trap); the screenshot lies, events.json does not.
#
# WHY --network=host: this box's two networking traps both vanish. Under
# pasta, the LAN IP refers back to the container itself (LAN-IP trap), and
# published preview ports need host-gateway juggling. In the host netns the
# container resolves via pi-hole on 127.0.0.1, reaches traefik at the LAN IP,
# and sees `podman run -p 127.0.0.1:PORT` previews — exactly like a host
# shell. The run is trusted local tooling; isolation buys nothing here.
#
# THE CONTROL PLANE, UNDER ITS GATE: `shot daedalus quick|run …` runs the
# same image with no network, through the private controller socket.
# The runner maps browser reads to GETs. Both Rust and the private API
# check the reader's scope. It cannot perform admin actions.
# The token is machine state minted below
# (<machineState>/shotter/reader.env; rotation is in the unit's comment), handed to
# the container as READER_TOKEN through fleet.dashboard, and to the run as
# the same env file; runner.mjs sends it to that one origin and nowhere else.
#
# THE STATS SURFACE: <stateRoot>/shotter/stats.json (totals + last run) and
# history.jsonl (one line per run, append-only). Stable schema — read by the
# Claude page in daedalus (src/lib/dashboard/shotter.ts) through the
# read-only mount this module contributes below.
#
# DEPLOY SCREENSHOTS: per registry app, a path unit on the deploy state file
# (/var/lib/app-deploy/<name> — written ONLY on real deploys; deploy.sh's
# "no change" tick exits before touching it) fires `shot quick` at the app's
# hostname and publishes <stateDir>/deploys/<name>.{png,json} — the newest
# slice plus a pointer record. Daedalus's app Overview renders it as the
# Vercel-style deployment preview. The run itself lands in the normal
# archive/ledger under the label `deploy-<name>`.
#
# POST-DEPLOY CHECKS: the same trigger, one step further. A screenshot proves
# the page answered; a check proves it WORKS. `assets/checks/<app>.mjs` is an
# ordinary `shot run` driver — the file's existence IS the wiring, so dropping
# one in (and `git add`-ing it, as the flake only sees tracked files) creates
# `shot-check-<app>.{path,service}` on the next rebuild, and an app with no
# driver gets nothing. Each unit is in `fleet.monitoredJobs`, so a thrown
# assertion is a failed unit and an email naming it. These are the checks the
# app repos' deleted GitHub Actions workflows used to run: they need a booted
# server and a browser, which the image build (`pnpm ci`) cannot provide and
# the deployed app already is. They OBSERVE — nothing in the deploy path waits
# on them, so a red check never blocks or reverts a deploy.
#
# UPGRADING PLAYWRIGHT: the `shotter` row on daedalus's System › Updates.
# The npm package version inside the image MUST match the image tag —
# Playwright refuses browsers from a different revision — so it is derived
# from the Playwright base tag in site/images.lock.json.

{
  config,
  lib,
  pkgs,
  mkLocalImage,
  ...
}:

let
  playwrightTag = builtins.head (builtins.match ".*:([^:]+)@sha256:.*" playwrightBase);
  playwrightVersion = builtins.head (builtins.match "v([0-9.]+)-.*" playwrightTag);
  playwrightBase = config.fleet.images.shotter;

  stateDir = "${config.fleet.stateRoot}/shotter";

  # The control plane's reader token (see the header), and where it is spent.
  readerEnv = "${config.fleet.machineState}/shotter/reader.env";
  webOrigin = "https://${config.fleet.webApps.daedalus.hostname}";

  # Context = generated Containerfile + the committed runner. The npm install
  # is tiny (browsers already ship in the base image; the skip env stops the
  # postinstall from re-downloading ~500MB of them).
  imageContext = pkgs.runCommand "shotter-image-context" { } ''
    mkdir -p $out
    cp ${./assets/runner.mjs} $out/runner.mjs
    cat > $out/Containerfile <<EOF
    ARG BASE
    FROM \''${BASE}
    WORKDIR /opt/lab
    ENV PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1
    RUN npm install --no-audit --no-fund playwright@${playwrightVersion}
    COPY runner.mjs /opt/lab/runner.mjs
    EOF
  '';

  labImage = mkLocalImage {
    name = "shotter";
    tagPrefix = "pw${playwrightVersion}";
    bases.BASE = playwrightBase;
    contextDir = imageContext;
    # No consumer unit exists (runs are ad-hoc `podman run --rm`), so the
    # build gates boot completion instead. Layer cache makes the no-change
    # case ~instant; only a fresh box pays the base-image pull here.
    gates = [ "multi-user.target" ];
  };

  shot = pkgs.writeShellApplication {
    name = "shot";
    runtimeInputs = with pkgs; [
      podman
      jq
      coreutils
      findutils
    ];
    text = ''
      # shot — headless-browser verification. Doc: the shotter module's header.
      ROOT="${stateDir}"
      IMAGE="${labImage.image}"

      # Rootless podman state belongs to the operator; re-exec if invoked as
      # anyone else (root timer, sudo shell).
      if [ "$(id -un)" != "${config.fleet.operator.user}" ]; then
        exec /run/wrappers/bin/sudo -u ${config.fleet.operator.user} "$0" "$@"
      fi
      XDG_RUNTIME_DIR="/run/user/$(id -u)"
      export XDG_RUNTIME_DIR
      mkdir -p "$ROOT/runs" "$ROOT/profiles"

      usage() {
        cat <<'EOF'
      shot — drive a real Chromium against this box's apps, get back an
      agent-readable run directory (sliced PNGs + events.json + summary.json).

        shot quick <url> [label] [-- --viewport WxH --settle MS]
            Open the URL, settle, screenshot the whole page in slices.
        shot run <driver.mjs> [label] [-- --state NAME --viewport WxH]
            Run a driver: export default async ({ page, context, browser,
            snap, snapFull, log, sleep, args, out }) => { ... }
            Plain Playwright page API; import nothing. --state persists
            cookies/localStorage across runs (login once, reuse).
        shot daedalus quick </path> [label] · shot daedalus run <driver.mjs> [label]
            Read the active controller with the GET-only reader.
        shot ls [n]        recent runs, one line each
        shot show [id]     summary.json + files of a run (default: latest)
        shot dir [id]      print a run directory path (for Read on the PNGs)
        shot stats         totals + disk usage
        shot prune [--days N] [--keep N]   default: 30 days, keep 40

      Read events.json before trusting the pictures: a page can render fine
      over a broken deploy (stylesheet 404s, console errors, failed XHRs).
      EOF
      }

      latest_run() { find "$ROOT/runs" -mindepth 1 -maxdepth 1 -type d -printf '%f\n' 2>/dev/null | sort | tail -1; }

      cmd="''${1:-help}"
      shift || true

      # The reader has no network. It reaches the controller by socket.
      NET=(--network=host)
      if [ "$cmd" = daedalus ]; then
        NET=(--network=none -v /run/daedalus-web:/run/web:ro --env-file "${readerEnv}"
          -e READER_SOCKET=1 -e "READER_ORIGIN=${webOrigin}")
        cmd="''${1:-help}"
        shift || true
        if [ "$cmd" = quick ] && [ "''${1:0:1}" = / ]; then
          set -- "${webOrigin}$1" "''${@:2}"
        fi
      fi

      case "$cmd" in
        quick)
          url="''${1:?usage: shot quick <url> [label]}"
          shift
          label="''${1:-}"
          if [ -n "$label" ] && [ "$label" != "--" ]; then shift; else label=""; fi
          [ "''${1:-}" = "--" ] && shift
          if [ -z "$label" ]; then
            label="$(printf '%s' "$url" | sed -E 's#^https?://##; s#[/:?].*$##; s#\.${lib.escapeRegex config.fleet.baseDomain}$##')"
          fi
          label="$(printf '%s' "$label" | tr -c 'a-zA-Z0-9._-' '-' | sed 's/-*$//')"
          run_id="$(date +%Y%m%d-%H%M%S)-$label"
          # On failure the run dir matters MOST (failure shot + events.json),
          # so echo it before propagating the runner's exit code.
          rc=0
          podman run --rm "''${NET[@]}" --shm-size=1g -v "$ROOT:/lab" "$IMAGE" \
            node /opt/lab/runner.mjs --out "/lab/runs/$run_id" --url "$url" --label "$label" "$@" || rc=$?
          echo "→ $ROOT/runs/$run_id"
          exit "$rc"
          ;;
        run)
          script="''${1:?usage: shot run <driver.mjs> [label]}"
          shift
          script="$(realpath "$script")"
          label="''${1:-}"
          if [ -n "$label" ] && [ "$label" != "--" ]; then shift; else label=""; fi
          [ "''${1:-}" = "--" ] && shift
          [ -z "$label" ] && label="$(basename "$script" .mjs)"
          label="$(printf '%s' "$label" | tr -c 'a-zA-Z0-9._-' '-' | sed 's/-*$//')"
          run_id="$(date +%Y%m%d-%H%M%S)-$label"
          rc=0
          podman run --rm "''${NET[@]}" --shm-size=1g -v "$ROOT:/lab" \
            -v "$script:/work/driver.mjs:ro" "$IMAGE" \
            node /opt/lab/runner.mjs --out "/lab/runs/$run_id" --script /work/driver.mjs --label "$label" "$@" || rc=$?
          echo "→ $ROOT/runs/$run_id"
          exit "$rc"
          ;;
        ls)
          n="''${1:-15}"
          tail -n "$n" "$ROOT/history.jsonl" 2>/dev/null \
            | jq -r '[.id, (if .ok then "ok  " else "FAIL" end),
                      "\(.shots) shots",
                      "cerr=\(.counts.consoleError) perr=\(.counts.pageError) req!=\(.counts.requestFailed) 4xx=\(.counts.http4xx) 5xx=\(.counts.http5xx)"
                     ] | join("  ")' \
            || echo "no runs yet"
          ;;
        show)
          id="''${1:-$(latest_run)}"
          [ -n "$id" ] || { echo "no runs yet"; exit 1; }
          jq . "$ROOT/runs/$id/summary.json"
          echo
          ls -1 "$ROOT/runs/$id"
          ;;
        dir)
          id="''${1:-$(latest_run)}"
          [ -n "$id" ] || { echo "no runs yet"; exit 1; }
          echo "$ROOT/runs/$id"
          ;;
        stats)
          jq . "$ROOT/stats.json" 2>/dev/null || echo "no runs yet"
          du -sh "$ROOT/runs" 2>/dev/null || true
          ;;
        prune)
          days=30
          keep=40
          while [ $# -gt 0 ]; do
            case "$1" in
              --days) days="$2"; shift 2 ;;
              --keep) keep="$2"; shift 2 ;;
              *) shift ;;
            esac
          done
          # Oldest first by modification time, not by name: a hand-named
          # run sorts after every dated one and would count as "newest".
          mapfile -t all < <(find "$ROOT/runs" -mindepth 1 -maxdepth 1 -type d -printf '%T@ %f\n' 2>/dev/null | sort -n | cut -d' ' -f2-)
          total=''${#all[@]}
          cut=$((total - keep))
          [ "$cut" -lt 0 ] && cut=0
          pruned=0
          for d in "''${all[@]:0:$cut}"; do
            if [ -n "$(find "$ROOT/runs/$d" -maxdepth 0 -mtime +"$days" 2>/dev/null)" ]; then
              rm -rf "''${ROOT:?}/runs/''${d:?}"
              pruned=$((pruned + 1))
            fi
          done
          echo "pruned $pruned run(s); $((total - pruned)) kept"
          ;;
        help | *)
          usage
          ;;
      esac
    '';
  };

  # The apps both deploy-triggered sections act on: an app run from its image with a
  # deploy timer and a hostname to point a browser at.
  shotApps = lib.filterAttrs (
    _: a: a.stage != "off" && a.deploy.enable && !a.source.dev
  ) config.fleet.apps;
  hostOf = name: a: if a.hostname != null then a.hostname else "${name}.${config.fleet.baseDomain}";

  # Drivers are discovered, not registered: the checks directory IS the
  # registry, so there is no second place to forget. A driver whose name is not
  # a deployable app is a typo, and fails eval rather than sitting inert.
  inherit (config.fleet.modules.shotter) checks;
  checkDrivers = lib.optionals (checks != null) (
    lib.filter (n: lib.hasSuffix ".mjs" n) (lib.attrNames (builtins.readDir checks))
  );
  driverApps = map (lib.removeSuffix ".mjs") checkDrivers;
  checkApps = lib.filter (n: shotApps ? ${n}) driverApps;
  strayCheckApps = lib.subtractLists checkApps driverApps;
in
{
  options.fleet.modules.shotter.enable = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = "The headless-browser lab (shot) and the post-deploy checks.";
  };
  options.fleet.modules.shotter.checks = lib.mkOption {
    type = lib.types.nullOr lib.types.path;
    default = null;
    description = "A directory of post-deploy check drivers, `<app>.mjs` each, named after the deployable app it checks. Null: no checks.";
  };

  config = lib.mkIf config.fleet.modules.shotter.enable (
    lib.mkMerge [
      {
        fleet.daedalus.viewer.units = [
          "shotter-image"
          "shotter-prune"
        ];
        fleet.statePaths."${stateDir}" = {
          uid = 0;
        };

        environment.systemPackages = [ shot ];

        # The census (the engine's platform/census) loads the control plane's
        # main pages through shot and reads their events. The full walk of
        # every screen is the end-to-end battery's, not the census's.
        fleet.census.checks.control-plane-pages = lib.mkIf config.fleet.modules.daedalus.enable {
          description = "The control plane's main pages load in a browser with no error";
          command =
            config.fleet.census.mkCheck "control-plane-pages"
              [
                shot
                pkgs.jq
                pkgs.gnused
                pkgs.coreutils
              ]
              {
                PAGES = "/ /apps /c/system /settings";
              }
              ./assets/census-pages.sh;
        };

        # The Shotter tab on daedalus's Claude page reads the stats surface and
        # serves run screenshots out of the archive. The stack that OWNS the
        # files contributes the bind through fleet.dashboard, rather than the
        # apps platform learning about shotter — and rather than defining a
        # volume on a container that does not exist when daedalus is off. The
        # version env var rides along so the tab's changelog compares against
        # THIS pin instead of restating it in TypeScript.
        fleet.dashboard.shotter = {
          volumes = [ "${stateDir}:/shotter:ro" ];
          env.SHOTTER_PLAYWRIGHT_VERSION = playwrightVersion;
        };

        # The base on System › Updates. No container runs it: `shot` does, ad hoc.
        fleet.manualPins = lib.mkMerge [
          labImage.pins
          {
            shotter = {
              upstream = "microsoft/playwright";
              note = "The npm playwright inside follows the tag (playwrightVersion is derived from playwrightTag).";
            };
          }
        ];

        systemd.services.shotter-image = labImage.service;

        # The archive grows ~0.5–1 MB per screenshot; a busy verification session
        # is 40 MB. Weekly prune keeps it bounded without losing recent history.
        systemd.services.shotter-prune = {
          description = "Prune old shotter runs";
          serviceConfig = {
            Type = "oneshot";
            User = config.fleet.operator.user;
            Group = config.fleet.operator.group;
            ExecStart = "${shot}/bin/shot prune";
          };
        };
        systemd.timers.shotter-prune = {
          wantedBy = [ "timers.target" ];
          timerConfig = {
            OnCalendar = "Sun 04:20";
            Persistent = true;
            RandomizedDelaySec = 1800;
          };
        };
        fleet.monitoredJobs.shotter-prune = { };
      }

      # ── the control plane's reader token ──────────────────────────────────
      # Minted once, by the stack that spends it, into machine state: the
      # container reads it as READER_TOKEN (fleet.dashboard's env file) and
      # `shot daedalus` hands the same file to its run; with the legacy sign-in
      # off (6.4.5) the controller checks the token itself, against the same file
      # on every request (agent/src/service/web/sole.rs). Rotate by deleting the
      # file, then restarting this unit and podman-app-daedalus — the container
      # reads its env files only when it starts.
      (lib.mkIf config.fleet.modules.daedalus.enable {
        fleet.dashboard.shotter.envFiles = [ readerEnv ];

        systemd.services.shotter-reader-token = {
          description = "Mint the token shot reads daedalus with";
          before = [ "podman-app-daedalus.service" ];
          wantedBy = [
            "podman-app-daedalus.service"
            "multi-user.target"
          ];
          after = [ "local-fs.target" ];
          path = [
            pkgs.openssl
            pkgs.coreutils
          ];
          serviceConfig = {
            Type = "oneshot";
            RemainAfterExit = true;
          };
          script = ''
            set -eu
            install -d -m 0700 -o ${config.fleet.operator.user} -g ${config.fleet.operator.group} "${dirOf readerEnv}"
            if [ ! -s "${readerEnv}" ]; then
              TOKEN=$(openssl rand -hex 32)
              install -m 0600 -o ${config.fleet.operator.user} -g ${config.fleet.operator.group} /dev/stdin "${readerEnv}" <<EOF
            READER_TOKEN=$TOKEN
            EOF
            fi
          '';
        };
      })

      # ── vendor pages ────────────────────────────────────────────────────────
      # The pages daedalus cannot read itself. gigabyte.com refuses every
      # plain HTTP client (Akamai's bot manager: curl, Node's fetch, a bare
      # headless Chromium and Anthropic's fetcher all get a 403) but not a
      # browser that looks like one, and this stack has the browser. So the
      # Motherboard tab's BIOS list for a Gigabyte board is read HERE:
      # daedalus writes the pages it wants to <boards>/request.json
      # (`fleet.daedalus.boardsDir`; the controller's agent/src/service/web/nodes/system.rs),
      # this unit reads each with assets/vendor/gigabyte-bios.mjs and copies
      # the result to <boards>/<id>.json, and the tab draws it. A path unit
      # fires on the request, so the first look at a new board answers within a
      # minute; the timer keeps the lists a day old at most. One page per
      # board, a few times a day at the very most: nothing here is a crawl.
      {
        systemd.services.shot-board-pages = {
          description = "Read the vendor BIOS pages daedalus asked for, with a real browser";
          serviceConfig = {
            Type = "oneshot";
            User = config.fleet.operator.user;
            Group = config.fleet.operator.group;
          };
          path = [
            shot
            pkgs.jq
            pkgs.coreutils
            pkgs.gnused
          ];
          script = ''
            boards="${config.fleet.daedalus.boardsDir}"
            req="$boards/request.json"
            [ -s "$req" ] || { echo "no request"; exit 0; }
            mapfile -t pages < <(jq -r '.pages[] | select(.url | startswith("https://www.gigabyte.com/")) | "\(.id)=\(.url)"' "$req")
            [ "''${#pages[@]}" -gt 0 ] || { echo "nothing to read"; exit 0; }
            # The run dir from the run's own last line, not `shot dir`: that
            # one sorts run names, and a hand-named run sorts after a dated one.
            dir="$(shot run ${./assets/vendor}/gigabyte-bios.mjs board-pages -- -- "''${pages[@]}" \
              | sed -n 's/^→ //p' | tail -1)"
            [ -d "$dir" ] || { echo "no run directory"; exit 1; }
            for f in "$dir"/gigabyte-*.json; do
              [ -e "$f" ] || continue
              cp "$f" "$boards/.$(basename "$f").tmp" && mv "$boards/.$(basename "$f").tmp" "$boards/$(basename "$f")"
              echo "published $(basename "$f")"
            done
          '';
        };
        systemd.paths.shot-board-pages = {
          description = "Watch daedalus's board-page request";
          wantedBy = [ "multi-user.target" ];
          pathConfig.PathChanged = "${config.fleet.daedalus.boardsDir}/request.json";
        };
        systemd.timers.shot-board-pages = {
          wantedBy = [ "timers.target" ];
          timerConfig = {
            OnCalendar = "06:40";
            Persistent = true;
            RandomizedDelaySec = 3600;
          };
        };
        fleet.monitoredJobs.shot-board-pages = { };
      }

      # ── deploy screenshots ──────────────────────────────────────────────────
      # One path unit + oneshot per registry app. Local-source apps are excluded
      # (no deploy timer, so the state file never moves), `stage = "off"` apps
      # have no hostname to shoot. A proxy-auth'd app photographs its Pocket ID
      # gate — which IS what an anonymous visitor sees, so it stays honest.
      #
      # The unit publishes even when the page errored (the failure shot is the
      # useful one) but then exits with the runner's code, so a deploy whose
      # page will not render shows up in `systemctl --failed` without email.
      {
        systemd.services = lib.mapAttrs' (
          name: a:
          lib.nameValuePair "shot-deploy-${name}" {
            description = "Screenshot ${name} after a deploy";
            serviceConfig = {
              Type = "oneshot";
              # As the operator directly (shot re-execs to that user anyway, and the sudo
              # hop from a root unit would log a PAM session per deploy).
              User = config.fleet.operator.user;
              Group = config.fleet.operator.group;
            };
            path = [
              shot
              pkgs.coreutils
              pkgs.findutils
              pkgs.gnused
              pkgs.jq
            ];
            script = ''
              rc=0
              # 16:10 viewport — the shape daedalus's preview frame draws, so the
              # first slice fits it exactly instead of being cropped.
              out="$(shot quick "https://${hostOf name a}/" "deploy-${name}" -- --viewport 1280x800)" || rc=$?
              dir="$(printf '%s\n' "$out" | tail -n1 | sed 's/^→ //')"
              [ -d "$dir" ] || { echo "no run dir produced"; exit 1; }
              first="$(find "$dir" -maxdepth 1 -name '*.png' | sort | head -n1)"
              [ -n "$first" ] || { echo "run produced no screenshot"; exit 1; }
              mkdir -p "${stateDir}/deploys"
              # tmp+mv both files: daedalus reads them live off the mount.
              install -m 0644 "$first" "${stateDir}/deploys/${name}.png.tmp"
              mv "${stateDir}/deploys/${name}.png.tmp" "${stateDir}/deploys/${name}.png"
              digest="$(cut -d' ' -f1 /var/lib/app-deploy/${name} 2>/dev/null || true)"
              jq -n --arg run "$(basename "$dir")" --arg digest "$digest" \
                --argjson ok "$([ "$rc" -eq 0 ] && echo true || echo false)" --arg at "$(date -Is)" \
                '{runId:$run, digest:(if $digest == "" then null else $digest end), ok:$ok, at:$at}' \
                > "${stateDir}/deploys/${name}.json.tmp"
              mv "${stateDir}/deploys/${name}.json.tmp" "${stateDir}/deploys/${name}.json"
              exit "$rc"
            '';
          }
        ) shotApps;

        systemd.paths = lib.mapAttrs' (
          name: _:
          lib.nameValuePair "shot-deploy-${name}" {
            description = "Watch ${name}'s deploy state for the screenshot hook";
            wantedBy = [ "multi-user.target" ];
            # PathChanged (not PathModified): fires on close-after-write, which is
            # deploy.sh finishing its state write — one shot per deploy.
            pathConfig.PathChanged = "/var/lib/app-deploy/${name}";
          }
        ) shotApps;
      }

      # ── post-deploy checks ──────────────────────────────────────────────────
      # Same trigger as the screenshot, one step further: run the app's driver and
      # fail loudly if an assertion does not hold. Only apps with a driver in
      # assets/checks get a unit.
      #
      # Three properties this shape buys, each one deliberate:
      #   - it OBSERVES. The deploy unit does not wait on this, does not order
      #     before it and never sees its exit code; a red check cannot block, slow
      #     or revert a deploy. It only decides whether the operator gets mail.
      #   - the drivers are nix-installed, from assets/checks into the store, and
      #     the unit runs the STORE path. The shotter drivers dir under stateRoot
      #     is app state that no rebuild reproduces — a check that lives there is
      #     one `rm` away from silently never running again.
      #   - failure names the assertion. Each driver collects its failures and
      #     throws one error listing them; the runner exits 2, the unit fails, and
      #     monitoredJobs' notify-email@ mails `systemctl status` + 40 journal
      #     lines — which is exactly the PASS/FAIL log and the thrown list.
      {
        systemd.services = lib.listToAttrs (
          map (name: {
            name = "shot-check-${name}";
            value = {
              description = "Assert ${name} still works after a deploy";
              # Ordered after the screenshot only so the two browsers do not start
              # at the same instant on a shared trigger. Not a dependency: the
              # check still runs when the screenshot fails.
              after = [ "shot-deploy-${name}.service" ];
              serviceConfig = {
                Type = "oneshot";
                User = config.fleet.operator.user;
                Group = config.fleet.operator.group;
              };
              path = [ shot ];
              # The URL comes from the app's published hostname; a driver's own
              # default is a local dev server, so a hand-run against the live app
              # passes the URL the same way: `shot run <driver> -- -- <url>`.
              script = ''
                exec shot run ${checks}/${name}.mjs "check-${name}" \
                  -- --viewport 1280x900 -- "https://${hostOf name shotApps.${name}}/"
              '';
            };
          }) checkApps
        );

        systemd.paths = lib.listToAttrs (
          map (name: {
            name = "shot-check-${name}";
            value = {
              description = "Watch ${name}'s deploy state for the post-deploy check";
              wantedBy = [ "multi-user.target" ];
              pathConfig.PathChanged = "/var/lib/app-deploy/${name}";
            };
          }) checkApps
        );

        # A driver whose name is not a deployable app is a typo that would
        # otherwise sit inert forever — the one failure mode the
        # directory-as-registry shape can have.
        assertions = [
          {
            assertion = strayCheckApps == [ ];
            message =
              "shotter: assets/checks has driver(s) for ${lib.concatStringsSep ", " strayCheckApps}, "
              + "which are not deployable fleet apps — rename the file or drop it.";
          }
        ];

        # A broken app after a deploy is exactly the thing worth an email.
        fleet.monitoredJobs = lib.listToAttrs (
          map (name: {
            name = "shot-check-${name}";
            value = { };
          }) checkApps
        );
      }
    ]
  );
}
