# The T3 Code package this box runs: nixpkgs' own recipe (from the
# nixos-unstable input), building the release the stack pins rather than the
# one nixpkgs happens to carry. A function, because two callers need it: the
# stack (t3code.nix) with the pinned values, and the helper that works out the
# hashes of a newer release (assets/candidate.sh), which evaluates it with a
# placeholder hash and reads the real one from the mismatch.
#
# Hashes are sha256 in nix's base32, not SRI: the control plane's
# version-update agent writes them, and it admits no `/` or `=`.
{
  pkgs,
  version,
  rev,
  srcHash,
  pnpmHash,
  cargoHash,
}:

let
  unwrapped = pkgs.t3code.unwrapped.overrideAttrs (
    _: old: {
      inherit version;
      src = pkgs.fetchFromGitHub {
        owner = "pingdotgg";
        repo = "t3code";
        inherit rev;
        sha256 = srcHash;
      };
      # nixpkgs pins the dev host to 127.0.0.1 with a strict replace; upstream
      # does that itself since 0.1.14, so the line it looks for is gone there.
      postPatch =
        builtins.replaceStrings
          [ "--replace-fail 'const host = explicitHost" ]
          [ "--replace-quiet 'const host = explicitHost" ]
          old.postPatch;
      # Claude Opus 5.6 and Sonnet 5.6 reached the manifest upstream after
      # 0.1.14 (pingdotgg/t3code 4c102a8, 2026-12-21), with Opus 5.6 as the
      # Claude default. Carried for this release alone: a newer one either has
      # it or is built without it, never half-patched.
      patches =
        (old.patches or [ ]) ++ pkgs.lib.optional (version == "0.1.14") ./assets/claude-5-6-models.patch;
      # The recipe derives this from the final src, so only its hash moves.
      pnpmDeps = old.pnpmDeps.overrideAttrs (_: {
        outputHash = pnpmHash;
        outputHashAlgo = "sha256";
      });
    }
  );
  # The monitor has its own Cargo.lock in this same release. buildRustPackage
  # computes its vendor tree from the final cargoHash.
  wrapper = pkgs.t3code.override { t3code-unwrapped = unwrapped; };
  monitor = wrapper.resourceMonitor.overrideAttrs (_: {
    cargoHash = builtins.convertHash {
      hash = cargoHash;
      hashAlgo = "sha256";
      toHashFormat = "sri";
    };
  });
in
# Without the CLIs the wrapper would put on PATH: the agent is the box's own
# `claude`, and git and gh are the operator's.
wrapper.override {
  t3code-resource-monitor = monitor;
  enableCodex = false;
  enableGitHub = false;
  enableGit = false;
}
