# github.com/elkimek/getbased-agents — the monorepo every getbased agent
# tool now lives in (the standalone getbased-mcp and getbased-rag repos are
# archived). knowledge.nix builds packages/rag + packages/dashboard from
# it, mcp.nix packages/mcp. Pinned by commit rather than PyPI version: its
# git tags lag PyPI, and a commit is what can be read.
#
# `versions` are what packages/*/pyproject.toml say at that commit, for the
# dashboard (getbased.nix hands them over). The host pins them
# (fleet.modules.getbased.release.agents). Bump: move rev, hash and
# versions together (nix flake prefetch github:elkimek/getbased-agents/<rev>);
# `constraints` follows the new uv.lock by itself.
#
# `constraints` is upstream's uv.lock at that commit, exported (offline, at
# build time) as a pip constraints file: every third-party package the
# images install, at the exact version upstream locked. The packages'
# pyproject.toml files only give floors (`onnxruntime>=1.31.0`), so without
# it each rebuild took whatever PyPI served that day — which is how
# onnxruntime 1.32.0, published four days before Microsoft pulled its
# repository, reached the box. Workspace packages are left out: they are
# installed from this same tree.
pkgs: pin:
let
  src = pkgs.fetchFromGitHub {
    owner = "elkimek";
    repo = "getbased-agents";
    inherit (pin) rev hash;
  };
in
{
  inherit src;
  constraints =
    pkgs.runCommand "getbased-agents-constraints.txt" { nativeBuildInputs = [ pkgs.uv ]; }
      ''
        cp -r ${src} src
        chmod -R u+w src
        cd src
        export HOME=$TMPDIR UV_CACHE_DIR=$TMPDIR/uv UV_OFFLINE=1 UV_NO_PROGRESS=1
        uv export --frozen --no-hashes --no-dev --all-packages --all-extras \
          --no-emit-workspace --no-header --no-annotate -o $out
      '';
  versions = {
    inherit (pin) rag dashboard mcp;
  };
}
