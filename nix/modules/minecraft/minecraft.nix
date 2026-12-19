# minecraft — Paper server, near-vanilla, published straight to the internet.
#
# Two containers: the server itself, and mc-monitor beside it turning the
# server-list-ping protocol into Prometheus metrics.
#
# ── why the game port is forwarded, and traefik is not involved ────────────
#
# Every other HTTP service here reaches the world through the Cloudflare
# tunnel. Minecraft cannot, and the reason is layer 7 rather than transport,
# which is worth writing down because "it is TCP, so traefik can do it" is the
# intuitive and wrong answer:
#
#   - Traefik's TCP routers match on SNI. Minecraft is a custom binary
#     protocol with no TLS, so there is no SNI to match — nothing for a router
#     to key on. (The pg 5432 TCP route works precisely because that one IS
#     TLS.)
#   - cloudflared does carry raw TCP, but only to a client running
#     `cloudflared access tcp`. A Minecraft launcher does not.
#   - Cloudflare Spectrum does proxy Minecraft Java at the edge, but it
#     "supports Cloudflare Tunnel integration only for HTTP/HTTPS
#     applications" — a TCP Spectrum app cannot originate from the tunnel, so
#     it would need this address reachable anyway.
#
# So the forward is structural, exactly like Factorio's. See
# fleet.directIngress below. What actually keeps strangers out is online-mode
# plus an ENFORCED whitelist, both evaluated during login, before a player is
# admitted — not the obscurity of the port, which crawlers index continuously.
#
# ── pasta, deliberately, unlike factorio ──────────────────────────────────
#
# networkRuns.minecraft.attachments is `[ ]`, so podman gives this container its own pasta
# instance and forwards 25565 into it directly. Factorio instead sits on
# traefik-net (it needs the bridge for its admin UI), which routes its
# published port through rootlessport — and rootlessport rewrites every
# client's source address to a 10.89.x.x bridge address.
#
# For a server anyone on the internet can reach, the real address is worth
# keeping: it is what makes a ban stick to more than a name, and what makes an
# abuse report legible. Nothing here needs to dial this container by name, so
# there is no bridge to give up. If pasta ever misbehaves the fallback is a
# private mc-net bridge and Factorio's rewritten addresses.
#
# ── the version is pinned twice, on purpose ───────────────────────────────
#
# The image ships no server jar; it downloads Paper for $VERSION at build
# $PAPER_BUILD on every start. So the two strings below ARE the running
# server, the same way FACTORIO_VERSION is — which is why daedalus reads them
# from here rather than keeping its own copy. Bump them together and restart.
#
# Minecraft moved to calendar versioning: 26.2 is the release that follows
# 1.21.11, and it requires Java 25, which is why the image tag is a `-java25`
# release (`<itzg release>-java25`) rather than the more commonly seen java21.
#
# ── state: running, whitelist-only ────────────────────────────────────────
#
# The server is up, the port is forwarded and everything around it — metrics,
# alerting, snapshots, replication, nightly archive — is live and verified.
# Only the accounts in the `roster` below get in; every other login is
# refused.

{
  config,
  appRun,
  lib,
  pkgs,
  mkRootlessContainer,
  mkDotenvSecret,
  ...
}:

let
  # What the container downloads on start. See the header: this is not a
  # record of the version, it is the version. Moved from Gaming › Minecraft
  # through fleet.versionPins below — keep each on its own line in exactly
  # this shape, which is how daedalus's version-update agent finds them.
  mcVersion = "26.3";
  paperBuild = "277";

  port = config.fleet.allocations.tcp "minecraft";
  dataDir = "${config.fleet.stateRoot}/minecraft";
  backupDir = "${config.fleet.data.minecraft}/backups";

  # The dataset the world lives on, found by its mountpoint rather than
  # named: a version bump converts the world for good, so the updater
  # snapshots this before switching and rolls back to it on failure.
  worldDataset = lib.findFirst (n: (config.fleet.zfs.datasets.${n}.mount or null) == dataDir) null (
    builtins.attrNames config.fleet.zfs.datasets
  );

  # Proof an update came up: the protocol's own status ping answering with
  # the new version, and the container running the new Paper build. A
  # container that is not running five minutes in is a failed start, not a
  # slow one. Output lands in the updater's log.
  verifyVersion = pkgs.writeShellScript "minecraft-verify-version" ''
    set -u
    export PATH=${
      lib.makeBinPath [
        pkgs.podman
        pkgs.jq
        pkgs.coreutils
        pkgs.util-linux
      ]
    }
    mc() {
      setpriv --reuid=${config.fleet.operator.user} --regid=${config.fleet.operator.group} --init-groups --inh-caps=-all \
        env HOME=${config.fleet.operator.home} XDG_RUNTIME_DIR=${config.fleet.operator.runtimeDir} podman "$@"
    }
    down=0
    for _ in $(seq 1 110); do
      if [ "$(mc inspect -f '{{.State.Running}}' minecraft 2>/dev/null)" = "true" ]; then
        down=0
        build=$(mc exec minecraft printenv PAPER_BUILD 2>/dev/null || true)
        got=$(mc exec minecraft mc-monitor status --json --host localhost 2>/dev/null |
          jq -r '.server_info.version.name // empty' 2>/dev/null || true)
        echo "verify: container build ''${build:-?}, ping says ''${got:-nothing yet}"
        if [ "$build" = "$NEW_BUILD" ]; then
          case "$got" in "$NEW_VERSION" | *" $NEW_VERSION") exit 0 ;; esac
        fi
      else
        down=$((down + 1))
        echo "verify: container not running ($down)"
        [ "$down" -ge 30 ] && exit 1
      fi
      sleep 10
    done
    exit 1
  '';

  # Who may join, and who may run commands: site.json `modules.players`,
  # written from Gaming › Minecraft in daedalus, which resolves every name
  # against Mojang before it lets one in — so each entry arrives with its
  # UUID and nothing here looks a name up. (It used to be itzg's WHITELIST
  # env, which resolves names at startup: a name that did not exist killed
  # the container seconds in behind a green unit.)
  #
  # NOT the container's env, on purpose: an env change recreates the
  # container and kicks everyone on. minecraft-roster below hands the list to
  # the running server instead. The document wins over the console: a
  # `/whitelist add` typed in-game lasts until the next sync.
  #
  # Empty is a valid resting state — the server runs and refuses every
  # login, so the forwarded port fails CLOSED.
  roster = config.fleet.site.players.minecraft or [ ];
  # The server's own file shapes, so the sync can drop them in whole.
  whitelistFile = pkgs.writeText "minecraft-whitelist.json" (
    builtins.toJSON (map (p: { inherit (p) uuid name; }) roster)
  );
  opsFile = pkgs.writeText "minecraft-ops.txt" (
    lib.concatMapStrings (p: "${p.name}\n") (lib.filter (p: p.op) roster)
  );
in
{
  options.fleet.modules.minecraft.enable = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = "The Paper Minecraft server on its router-forwarded port.";
  };

  config = lib.mkIf config.fleet.modules.minecraft.enable {
    fleet.daedalus.metricInputs = {
      "gaming.minecraft.metrics" = "MINECRAFT_METRICS";
      # Mojang's and Paper's feeds (the engine's daily/inputs/vendors.rs).
      "gaming.minecraft.feeds" = "MINECRAFT_FEEDS";
      # The roster's Mojang and crafthead profiles (the same reader, 6.1.2).
      "gaming.minecraft.profiles" = "MINECRAFT_PROFILES";
      "gaming.activity.loki" = "GAME_LOGS";
    };
    fleet.daedalus.viewer.units = [
      "minecraft-backup"
      "minecraft-roster"
    ];
    # Asked by fleet-upgrade-preflight before a reboot-level upgrade
    # (engine platform/upgrade-guard): RCON's own count, read-only.
    # Informational (WARN, never FAIL): whether players matter is the
    # operator's call on the day, not a gate.
    fleet.upgradeGuard.checks.minecraft-players = ''
      local l
      if ! l="$(podman_op exec minecraft rcon-cli list 2>&1)"; then
        echo "could not ask the server: $l"
        return 2
      fi
      echo "$l"
      case "$l" in "There are 0 "*) return 0 ;; esac
      return 2
    '';

    # Handed to the control plane (fleet.dashboard) so its tile renders what
    # the server actually runs instead of carrying a second copy of two
    # strings that must agree: the image downloads exactly this version at
    # this Paper build on every start, so the pin IS what runs. The page
    # cross-checks both against what the server reports over the status
    # ping, which is how a container that never restarted after a bump gives
    # itself away. Absent, not stale, when this stack is switched off.
    fleet.dashboard.minecraft.env = {
      MINECRAFT_VERSION = mcVersion;
      MINECRAFT_PAPER_BUILD = paperBuild;
    };

    # The two strings above, movable from the page. Patterns are Mojang's
    # release numbering and Paper's build ids.
    fleet.versionPins.minecraft = {
      container = "minecraft";
      fields = {
        version = {
          binding = "mcVersion";
          value = mcVersion;
          pattern = "[0-9]+(\\.[0-9]+){1,2}";
        };
        build = {
          binding = "paperBuild";
          value = paperBuild;
          pattern = "[0-9]{1,6}";
        };
      };
      dataset = worldDataset;
      verify = verifyVersion;
    };

    # RCON_PASSWORD, and nothing else — the whitelist and ops lists are above,
    # in the open, where they can be read in a review.
    sops.secrets."minecraft-env" = mkDotenvSecret (
      config.fleet.site.moduleVault + "/minecraft/env.sops"
    );

    # `[ ]` = pasta. See the header for why this one is not on traefik-net.
    fleet.networkRuns.minecraft.attachments = [ ];
    # The exporter, however, is dialled BY prometheus, so it does need the
    # bridge. It reaches the game the same way traefik reaches the *arrs.
    fleet.networkRuns.minecraft-monitor.attachments = [ "traefik" ];

    # The router forwards this port — see fleet.directIngress.
    fleet.directIngress.minecraft = {
      openFirewall = true;
      inherit port;
      proto = "tcp";
      note = "Minecraft is a bare binary protocol with no TLS, so it offers traefik no SNI to route on and the tunnel no HTTP to carry; online-mode plus an enforced whitelist are what actually gate it.";
    };

    # One name, everywhere. pi-hole answers fleet.wanHost with the LAN
    # address (declared in platform/ddclient, which owns that hostname), so
    # the same `<wanHost>:25565` a player types at home is the one that
    # works from a hotel — no second hostname, and no hairpin through the
    # router to reach a box on the same switch.

    fleet.statePaths = {
      # The dataset mountpoint itself. Declaring it also puts it in
      # state-paths.service's RequiresMountsFor, so nothing writes into the
      # empty underlay before ZFS mounts over it.
      "${dataDir}" = { };
      # /data is written by the server after the entrypoint drops to uid 1000,
      # which is host 100999 — hence the container uid here rather than 0.
      "${dataDir}/data" = {
        uid = 1000;
      };
      "${config.fleet.data.minecraft}" = { };
      "${backupDir}" = { };
    };

    fleet.logStacks.minecraft = [
      "minecraft"
      "minecraft-monitor"
    ];

    fleet.prometheusScrapes = [
      {
        job_name = "minecraft";
        static_configs = [ { targets = [ "minecraft-monitor:8080" ]; } ];
      }
    ];

    fleet.grafanaDashboardsByFolder."Gaming".minecraft = builtins.readFile ./assets/dashboard.json;

    # Router-forwarded and played on, like Factorio — and the itzg image
    # resolves the whitelist against Mojang at startup, so a restart is also
    # when a roster problem surfaces.
    fleet.imageUpdates.minecraft.ceremony = "live players get kicked; the world may need a format migration";

    virtualisation.oci-containers.containers.minecraft = mkRootlessContainer {
      networkVariant = "preserveClientAddress";
      inherit ((appRun "minecraft" "minecraft")) image;

      environment = (appRun "minecraft" "minecraft").environment // {

        VERSION = mcVersion;
        PAPER_BUILD = paperBuild;

        # Aikar's G1 flags with Xms=Xmx. Six gigabytes is generous for a
        # household server and deliberately not more: a bigger heap buys
        # nothing here and lengthens the mixed collections that cause the
        # tick stutter the flags exist to avoid.

        # ── who gets in ──────────────────────────────────────────────────
        # Mojang session auth. The single most important line in this file:
        # with it off, anyone may claim any username.
        # Without this the whitelist is only consulted at login, so a player
        # removed from the list stays connected until they choose to leave.
        # The roster is minecraft-roster's to write (see `roster` above); the
        # entrypoint leaves both files alone.
        # Off by default; stated because the query listener is the extra UDP
        # surface server-list crawlers scrape, and it buys us nothing —
        # mc-monitor uses the status ping, which is a different thing.

        # ── gameplay ─────────────────────────────────────────────────────
        MOTD = "${config.networking.hostName} · survival";

        # ── tick and I/O budget ──────────────────────────────────────────
        # Below view-distance on purpose: players see ten chunks out but only
        # eight tick, which is where most of the per-player main-thread cost
        # actually goes.
        # The world lives on NVMe behind ZFS, which already orders writes.
        # Leaving this on makes the server fsync each chunk inline on the
        # main thread, which shows up directly as tick time.

        # RCON listens on 25575 inside the netns and is NOT published — the
        # only way to it is `podman exec`, which is how the backup job below
        # quiesces the world.

        # Give Paper time to flush every region file before podman's timeout
        # takes the process out. Paired with --stop-timeout below.
        # Stated rather than left to default: autopause SIGSTOPs the JVM when
        # nobody is on, and every metrics scrape would then wake it — the
        # exporter beside this container would fight it once a minute.
      };

      environmentFiles = [ config.sops.secrets."minecraft-env".path ];

      ports = [ "${toString port}:${toString port}/tcp" ];

      inherit ((appRun "minecraft" "minecraft")) volumes;

      extraOptions = [
        # Must exceed STOP_DURATION. Factorio needs 30s for the same reason;
        # a Paper save of a grown world is slower, and being SIGKILLed
        # mid-save costs whatever happened since the last autosave.
        "--stop-timeout=120"
        # 6G heap plus JVM overhead. BOTH flags, always: podman writes
        # --memory-swap into memory.swap.max verbatim rather than subtracting
        # --memory the way the docker docs describe, and defaults it to twice
        # --memory — so --memory=8g alone would not kill until 24g.
        "--memory=8g"
        "--memory-swap=8g"
        "--pids-limit=512"
        # The JVM itself needs no capabilities — but the entrypoint starts as
        # root and drops to uid 1000, and that switch needs SETUID/SETGID.
        # `--cap-drop=ALL` alone kills the container in under a second with
        # "failed switching to 'minecraft:minecraft': operation not permitted",
        # and --rm plus Type=oneshot means the unit still reports success.
        #
        # These two and no more: the usual advice adds CHOWN as well, for the
        # entrypoint's chown of /data. It is not needed here because
        # fleet.statePaths above already hands over /data owned by 100999 —
        # verified by running with SETUID+SETGID only against the real bind
        # mount. Once dropped, the server is a plain unprivileged process and
        # holds none of this.
        "--cap-drop=ALL"
        "--cap-add=SETUID"
        "--cap-add=SETGID"
        # No --cpuset-cpus pinning the main thread onto the 12600K's P-cores,
        # tempting as it is: user@1000.service is delegated `cpu io memory
        # pids` and NOT cpuset, so podman would accept the flag and the
        # kernel would quietly ignore it.
      ];
    };

    # Protocol-level metrics rather than a plugin. Every Prometheus exporter
    # plugin for Paper is a version behind 26.2 and would have to be re-vetted
    # on each bump; the server-list ping is part of the protocol and cannot
    # go stale. It costs TPS, which a plugin would have given — read tick
    # health from spark when a question actually needs it.
    virtualisation.oci-containers.containers.minecraft-monitor = mkRootlessContainer {
      inherit ((appRun "minecraft" "minecraft-monitor")) image;
      cmd = [ "export-for-prometheus" ];
      environment = {
        # The game is in its own pasta netns, so it is reached the way traefik
        # reaches the *arrs: back out through the host's published port.
        EXPORT_SERVERS = "host.containers.internal:${toString port}";
      };
    };

    # ── the roster, without a restart ─────────────────────────────────────
    #
    # Runs after every container start (wantedBy + partOf) and on every
    # switch that changes the roster (the rendered files are in the script,
    # so the unit changes with them). The whitelist is replaced whole and
    # reloaded — with ENFORCE_WHITELIST on, a reload kicks anyone just
    # removed. Ops have no reload, so they are diffed and moved one command
    # at a time.
    systemd.services.minecraft-roster = {
      description = "Hand the Minecraft roster to the running server";
      after = [ "podman-minecraft.service" ];
      partOf = [ "podman-minecraft.service" ];
      wantedBy = [
        "podman-minecraft.service"
        "multi-user.target"
      ];
      path = [
        pkgs.podman
        pkgs.coreutils
        pkgs.gnugrep
        pkgs.jq
        pkgs.util-linux
      ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
      };
      script = ''
        set -euo pipefail
        mc() {
          setpriv --reuid=${config.fleet.operator.user} --regid=${config.fleet.operator.group} --init-groups --inh-caps=-all \
            env HOME=${config.fleet.operator.home} XDG_RUNTIME_DIR=${config.fleet.operator.runtimeDir} podman "$@"
        }

        if [ "$(mc inspect -f '{{.State.Running}}' minecraft 2>/dev/null || echo false)" != "true" ]; then
          echo "minecraft is not running; the next start runs this again"
          exit 0
        fi

        # RCON answers once the world is loaded, seconds to minutes after
        # the container starts.
        for _ in $(seq 1 60); do
          mc exec minecraft rcon-cli list > /dev/null 2>&1 && break
          sleep 5
        done
        mc exec minecraft rcon-cli list > /dev/null

        # As the server's own uid: /data is its, and --cap-drop=ALL leaves
        # container root unable to write there.
        mc exec -i --user 1000 minecraft sh -c \
          'cat > /data/whitelist.json.new && mv /data/whitelist.json.new /data/whitelist.json' \
          < ${whitelistFile}
        mc exec minecraft rcon-cli whitelist reload

        # Names only ever hold [A-Za-z0-9_] (fleet.site.players), so word
        # splitting is safe here.
        have=$( (mc exec minecraft cat /data/ops.json 2>/dev/null || echo '[]') | jq -r '.[].name' | sort -u)
        want=$(sort -u ${opsFile})
        for n in $(comm -13 <(echo "$have") <(echo "$want")); do
          mc exec minecraft rcon-cli op "$n"
        done
        for n in $(comm -23 <(echo "$have") <(echo "$want")); do
          mc exec minecraft rcon-cli deop "$n"
        done

        echo "roster: $(jq length ${whitelistFile}) allowed, $(grep -c . ${opsFile} || true) ops"
      '';
    };

    # ── backups ───────────────────────────────────────────────────────────
    #
    # A oneshot rather than the usual itzg/mc-backup sidecar. The sidecar
    # sleeps in a container where nothing watches it; a systemd unit joins
    # fleet.monitoredJobs and so gets failure mail AND a healthchecks
    # dead-man ping, which is what catches the backup that quietly stops
    # happening — the failure mode that actually loses a world.
    #
    # This is the third tier of three, and the only one that is a clean
    # snapshot: ZFS holds 15-minute crash-consistent copies of the world
    # alone, syncoid mirrors those to the HDD pool, and this writes a
    # quiesced archive to a different pool.
    systemd.services.minecraft-backup = {
      # Names the pool mount above the data root, as it always has.
      description = "Quiesce the Minecraft world and archive it to the data pool";
      after = [ "podman-minecraft.service" ];
      unitConfig.RequiresMountsFor = [
        dataDir
        config.fleet.data.minecraft
      ];
      path = [
        pkgs.podman
        pkgs.gnutar
        pkgs.zstd
        pkgs.coreutils
        pkgs.findutils
        pkgs.util-linux
      ];
      serviceConfig = {
        Type = "oneshot";
      };
      # Runs as ROOT, and has to. The server writes level.dat as 0600 owned by
      # its own uid (container 1000 = host 100999), so a job running as
      # the operator cannot read the single most important file in the world — and
      # tar says "Permission denied" for it while happily archiving everything
      # else. That is the worst possible failure for a backup: an archive that
      # looks complete and restores to nothing.
      #
      # setpriv for the podman calls, not runuser/sudo: those open a PAM
      # session per call and log a pair of lines each time. Same reason
      # the apps module and platform/podman-prune do it this way.
      script = ''
        set -euo pipefail
        stamp=$(date +%Y%m%d-%H%M%S)
        archive="${backupDir}/minecraft-$stamp.tar.zst"

        mc() {
          setpriv --reuid=${config.fleet.operator.user} --regid=${config.fleet.operator.group} --init-groups --inh-caps=-all \
            env HOME=${config.fleet.operator.home} XDG_RUNTIME_DIR=${config.fleet.operator.runtimeDir} podman "$@"
        }

        # A stopped server needs no quiescing — its files are already at rest.
        # And "the server is down" is not a reason to skip the backup; it is a
        # reason this copy might be the one that matters.
        if [ "$(mc inspect -f '{{.State.Running}}' minecraft 2>/dev/null || echo false)" = "true" ]; then
          # save-on MUST run again whatever happens below. A tar that fails
          # with saving still disabled leaves the server writing nothing to
          # disk until somebody notices, which is worse than no backup at all.
          trap 'mc exec minecraft rcon-cli save-on || true' EXIT
          mc exec minecraft rcon-cli save-off
          mc exec minecraft rcon-cli save-all flush
        fi

        # Jars, libraries and caches are re-downloadable and dominate the
        # archive; the world plus the handful of files describing the server
        # are the part that cannot be rebuilt.
        #
        # spark's tmp is excluded because Paper now bundles spark, and its
        # profiler scratch files appear and vanish while tar is walking the
        # tree — which tar reports as an error and would fail this job nightly
        # for a file nobody wants backed up.
        tar --use-compress-program='zstd -3 -T4' \
            --exclude=./logs \
            --exclude=./cache \
            --exclude=./libraries \
            --exclude=./versions \
            --exclude=./plugins/spark/tmp \
            --exclude='*.jar' \
            -cf "$archive" \
            -C "${dataDir}/data" .

        # The archive is written by root into an operator-owned directory; hand
        # it over so the whole backup tree has one owner.
        chown ${config.fleet.operator.user}:${config.fleet.operator.group} "$archive"

        # A world that cannot be restored is not a backup. Cheap proof that
        # the archive is readable AND that the one file everything else hangs
        # off actually made it in.
        tar --use-compress-program=zstd -tf "$archive" ./world/level.dat > /dev/null

        find "${backupDir}" -maxdepth 1 -name 'minecraft-*.tar.zst' -mtime +14 -delete
      '';
    };

    systemd.timers.minecraft-backup = {
      description = "Nightly Minecraft world archive";
      wantedBy = [ "timers.target" ];
      timerConfig = {
        # Not on the hour: the speedtest job at :00 saturates the WAN and
        # takes DNS with it for a couple of minutes.
        OnCalendar = "*-*-* 05:17:00";
        Persistent = true; # catch up if the box was off
        RandomizedDelaySec = "5m";
      };
    };

    # Mail on failure, and a dead-man ping so a backup that stops running is
    # noticed. Set the check's period to 1 day and grace to 2 hours in the
    # healthchecks UI — a self-provisioned check gets defaults that are wrong.
    fleet.monitoredJobs.minecraft-backup = {
      slug = "minecraft-backup";
    };
  };
}
