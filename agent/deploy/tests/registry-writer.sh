#!/usr/bin/env bash
# Two isolated test binaries. The first creates a private controller store.
# The second exercises the real dispatch entry points with test grants.
set -euo pipefail
cd "$(dirname "$0")/../.."
tmp=$(mktemp -d /tmp/registry-writer.XXXXXXXX)
trap 'rm -rf -- "$tmp"' EXIT
export DAEDALUS_TEST_REGISTRY="$tmp"
export DAEDALUS_CONTROLLER_STORE="$tmp/test.sqlite"
export DAEDALUS_CONTROLLER_SITE="$tmp/site"
export DAEDALUS_CONTROLLER_EXPORT="$tmp/export"
export DAEDALUS_DEPLOY_SITE_LOCK="$tmp/site.lock"
export DAEDALUS_DEPLOY_VERBS="$tmp/verbs"
export DAEDALUS_DEPLOY_BASE_DOMAIN=example.test
export DAEDALUS_DEPLOY_GITHUB_OWNER=fixture
export DAEDALUS_DEPLOY_GENERATION=rust
export DAEDALUS_DEPLOY_SCHEDULER=1
export DAEDALUS_DEPLOY_WRITER_GENERATION=1
export DAEDALUS_DEPLOY_EPOCH=fixture
unset DAEDALUS_DEPLOY_READER DAEDALUS_DEPLOY_READER_UID
mkdir -p "$tmp/site/vault/apps" "$tmp/export" "$tmp/verbs"
export DAEDALUS_APP_STATUS_SOCKET=disabled
export DAEDALUS_DEPLOY_BUILD_LOGS="$tmp/logs"
mkdir "$tmp/logs"
printf 'prefix\nlast\n' > "$tmp/logs/aa.log"
touch "$tmp/site.lock"
echo '{"schemaVersion":2,"apps":{}}' > "$tmp/export/applied.json"
echo '{"daedalusExport":1,"schemaVersion":1,"data":{"nixManaged":{},"operatorSecretApps":[]}}' > "$tmp/export/apps.json"
echo '{"daedalusExport":1,"schemaVersion":1,"data":{"takenHostnames":["taken.example.test"],"reservedLabels":{"reserved":"reserved"}}}' > "$tmp/export/publishing.json"
echo 'DEMO_SEALED=ENC[fixture]' > "$tmp/site/vault/apps/demo-env.sops"
cargo test --locked --offline -p daedalus-deploy --test registry_writer_fixture -- --ignored
test=registry_live::fixture::owned_registry_writes
if [[ ${1-} == --secret ]]; then
  # Disposable identities travel only over a pipe. Retain only recipients.
  one=$(age-keygen 2>/dev/null | age-keygen -y)
  two=$(age-keygen 2>/dev/null | age-keygen -y)
  export DAEDALUS_DEPLOY_AGE_RECIPIENTS="[\"$one\",\"$two\"]"
  export DAEDALUS_DEPLOY_SOPS_CONFIG="$tmp/.sops.yaml"
  DAEDALUS_DEPLOY_SOPS=$(command -v sops)
  export DAEDALUS_DEPLOY_SOPS
  printf 'creation_rules:\n  - path_regex: ^vault/\n    key_groups:\n      - age:\n          - %s\n          - %s\n' "$one" "$two" > "$tmp/.sops.yaml"
  test=secret::fixture::owned_secret_writes
fi
cargo test --locked --offline -p daedalus-agent --no-default-features --features controller --lib "service::web::deploy::writes::$test" -- --ignored --exact
