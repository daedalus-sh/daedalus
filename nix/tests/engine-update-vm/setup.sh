# Run as the disposable guest operator, never on the host.
set -euo pipefail
cd /home/fixture
git config --global user.name 'VM operator'
git config --global user.email vm@example.org
git init -q -b main engine
cd engine
mkdir -p agent/updates/src
contract=agent/updates/src/site-files.json
cp "$1" "$contract"
echo '{ outputs = { self }: {}; }' >flake.nix
git add .
git commit -qm base
git clone --bare -q . ../engine.git
git remote add origin /home/fixture/engine.git
git fetch -q origin

cd /srv/fixture
git init -q -b main
mkdir site
echo '{"managedBy":"daedalus","version":1,"identity":{"id":"home"}}' >site/site.json
echo '{"managedBy":"daedalus","version":1,"roles":{},"accounts":{}}' >site/infrastructure.json
cat >flake.nix <<'FLAKE'
{
  inputs.daedalus.url = "git+file:///home/fixture/engine?ref=main";
  outputs = { self, daedalus }: {};
}
FLAKE
git add .
nix flake lock
git add flake.lock
git commit -qm base
git clone --bare -q . /home/fixture/site.git
cat >.git/hooks/pre-commit <<'HOOK'
#!/bin/sh
test "$(cat /run/vm-case)" != 6
HOOK
chmod +x .git/hooks/pre-commit
git remote add origin /home/fixture/site.git
git fetch -q origin

cd /home/fixture
git clone -q engine.git next
cd next
jq '.files["infrastructure.json"] |= (.min=2 | .max=2 | .steps=[{"from":1,"defaults":{"annotations":{}}}])' "$contract" >new
mv new "$contract"
git commit -qam candidate
git push -q origin main
