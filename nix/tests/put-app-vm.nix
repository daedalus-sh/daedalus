# "Run Memos on studio" (Daedalus 1.0 card 11.6), for real, between two
# computers: a home, whose controller is the example host's own unit over
# empty folders, and `studio`, any Linux with the agent. A person signs in at
# the home, lets the computer in and puts an app of the catalog on it, one
# with a database and a secret made where it runs. It is opened by name; it
# outlives the home, and the power going on either side at any moment; and it
# is taken off, first with its data kept, then with nothing left.
#
# The images are the real ones, from a registry on `studio` that stands for
# docker.io.
#
# Not a flake check (no VM builds in CI). Run it by hand:
# `nix build --no-link .#vmtest-put-app -L`.
{
  pkgs,
  host,
  agent,
  # real-life-vm.nix begins the same way: its name, what it asks, and what
  # studio has more.
  name ? "put-app",
  asks ? ./put-app-vm.py,
  more ? {
    studio = { };
  },
}:
let
  inherit (pkgs) lib;
  image =
    {
      name,
      tag,
      digest,
      hash,
    }:
    let
      dir =
        pkgs.runCommand "image-${baseNameOf name}"
          {
            nativeBuildInputs = [ pkgs.skopeo ];
            SSL_CERT_FILE = "${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt";
            outputHashMode = "recursive";
            outputHashAlgo = "sha256";
            outputHash = hash;
          }
          "skopeo copy --insecure-policy --preserve-digests --tmpdir $TMPDIR docker://docker.io/${name}@${digest} dir:$out";
    in
    {
      reference = "docker.io/${name}:${tag}@${digest}";
      push = "skopeo copy --insecure-policy --preserve-digests --dest-tls-verify=false dir:${dir} docker://localhost:5000/${name}:${tag}";
    };
  # The amd64 half of each: the test runs on nothing else.
  memos = image {
    name = "neosmemo/memos";
    tag = "26.11.3";
    digest = "sha256:5466b9cc0b652b7f93bba3a3e5f4d77fd8552420c6e98ea07508a04d4bcef86a";
    hash = "sha256-awCJbJhS9R8ugQzvdBWs/arDUf1BYOfEq5k5GW1LOkA=";
  };
  database = image {
    name = "library/postgres";
    tag = "18.7-alpine";
    digest = "sha256:e36f9d7e8a6e720033ec2c0e2592d0bcbdd805a9dc76f03345ff107388c4af79";
    hash = "sha256-S42d00/Gw9lHQk5g89Or6XuMB0O/lU+Ip3aIu6IfyPQ=";
  };

  inherit
    (host.extendModules {
      modules = [
        {
          fleet.images = {
            memos = memos.reference;
            memos-database = database.reference;
          };
        }
      ];
    })
    config
    ;
  machines = import ./machines-vm.nix { inherit pkgs config agent; };
in
pkgs.testers.runNixOSTest {
  inherit name;
  skipTypeCheck = true;
  skipLint = true;
  nodes = {
    inherit (machines) home;
    studio = {
      imports = [
        machines.computer
        more.studio
      ];
      services.dockerRegistry.enable = true;
      environment.systemPackages = [ pkgs.skopeo ];
      virtualisation.containers.registries.settings.registry = [
        {
          prefix = "docker.io";
          location = "localhost:5000";
          insecure = true;
        }
      ];
      systemd.services.images-are-here = {
        wantedBy = [ "multi-user.target" ];
        after = [ "docker-registry.service" ];
        wants = [ "docker-registry.service" ];
        serviceConfig = {
          Type = "oneshot";
          RemainAfterExit = true;
          Restart = "on-failure";
          RestartSec = "1s";
          Environment = "HOME=/root";
          ExecStart = map (i: "${pkgs.skopeo}/bin/${i.push}") [
            memos
            database
          ];
        };
      };
    };
  };
  testScript =
    lib.concatStrings (
      lib.mapAttrsToList (k: v: "${k} = ${builtins.toJSON v}\n") {
        USER = config.fleet.operator.user;
        SITE = config.fleet.webApps.daedalus.hostname;
        REVISION = machines.revision;
        PORT = config.fleet.daedalus.controllerPort;
      }
    )
    + builtins.readFile ./memos-on-studio.py
    + "\n\n"
    + builtins.readFile asks;
}
