# mautrix-linkedin, built here from the release tag the host pins: nixpkgs
# has no package of it. v0.2611.0 is the first tag that sends the browser's
# own headers with a session (#70) and has the native password login; older
# tags send a hard-coded Chrome 141 against cookies from a newer browser,
# which LinkedIn reads as a stolen session. Same build as nixpkgs'
# mautrix-whatsapp with `withGoolm`: the pure-Go Olm, so no libolm. Moved by
# hand: read the release notes, bump the host's `version` and both hashes.
{
  lib,
  buildGoModule,
  fetchFromGitHub,
  version,
  hash,
  vendorHash,
}:

buildGoModule {
  pname = "mautrix-linkedin";
  inherit version;

  src = fetchFromGitHub {
    owner = "mautrix";
    repo = "linkedin";
    rev = "v${version}";
    inherit hash;
  };

  inherit vendorHash;

  subPackages = [ "cmd/mautrix-linkedin" ];
  tags = [ "goolm" ];

  ldflags = [
    "-s"
    "-w"
    "-X"
    "main.Tag=v${version}"
  ];

  meta = {
    homepage = "https://github.com/mautrix/linkedin";
    description = "Matrix-LinkedIn puppeting bridge";
    license = lib.licenses.agpl3Plus;
    mainProgram = "mautrix-linkedin";
  };
}
