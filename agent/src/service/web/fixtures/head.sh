#!/usr/bin/env bash
# Writes head.json: what Node answers for `machines.box_head` — `loadBoxHead`
# (lib/dashboard/box-head.ts) over a site export and a host snapshot written
# per case — computed by the real TypeScript in a throwaway node:24 with no
# network. Each case runs in a process of its own: `hostFacts` keeps its read
# for a minute, module-wide.
#
# A case holds the two files as text (null: no file); the Rust test
# (nodes/head.rs) writes the same text and compares the reply byte for byte.
# `arch` is `process.arch` in the container that recorded it (x64), which
# the test hands its pure half.
#
# Every value is made up: no machine of the box goes in here. Run after
# `app/node_modules` is installed (or name another with NODE_MODULES, mounted
# as an overlay); commit the result with any change to either implementation.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../../../.." && pwd)"
modules=()
if [ -n "${NODE_MODULES:-}" ]; then
  modules=(-v "$NODE_MODULES:/w/app/node_modules:O")
fi
podman run --rm --network none --log-driver=none -i -v "$repo:/w:ro" "${modules[@]}" -w /w/app \
  -e TZ=UTC -e DATABASE_URL=postgres://none@localhost/none docker.io/library/node:24 \
  bash -ec 'cat >/tmp/head.mts
    tsx=node_modules/.bin/tsx
    n=$($tsx /tmp/head.mts count)
    printf "{\"cases\":[\n"
    for i in $(seq 0 $((n - 1))); do
      [ "$i" -gt 0 ] && printf ",\n"
      $tsx /tmp/head.mts "$i"
    done
    printf "\n]}\n"' >"$here/head.json" <<'TS'
import { mkdirSync, rmSync, writeFileSync } from 'node:fs'

const site = (over: Record<string, unknown> = {}, nixos: Record<string, unknown> = {}) => ({
  hostname: 'tower',
  baseDomain: 'example.org',
  nixos: {
    version: '26.11.20261201.abcdef0',
    release: '26.11',
    codeName: 'Zokor',
    revision: null,
    kernel: '6.12.1',
    stateVersion: '25.11',
    ...nixos,
  },
  controlPlane: { label: null, previousLabel: null, hostname: null, aliases: [] },
  git: {
    box: { name: 'box', email: 'box@example.org' },
    operator: { name: 'op', email: 'op@example.org' },
  },
  ...over,
})
const board = (vendor: unknown, model: unknown) => ({
  vendor,
  model,
  version: '1.0',
  bios: { vendor: 'Some BIOS Vendor', version: '2.1', date: '01/02/2026' },
})
const hardware = (b: unknown = board('Micro-Star International Co., Ltd.', 'PRO Z1 (MS-0001)')) => ({
  board: b,
  chassis: { vendor: 'Chassis Maker' },
  cpu: { model: 'Some CPU', socket: 'LGA1', cores: 8, threads: 16, maxMhz: 5000 },
  memory: {
    slots: 4,
    maxCapacityGb: 128,
    populated: 2,
    totalGb: 32,
    modules: [
      { locator: 'A1', sizeGb: 16, type: 'DDR4', speedMts: 3200, manufacturer: 'M', partNumber: 'P', rank: 1 },
      { locator: 'B1', sizeGb: null, type: null, speedMts: null, manufacturer: null, partNumber: null, rank: null },
    ],
  },
})
// Every section the decoder reads, each with a row.
const facts = (over: Record<string, unknown> = {}) => ({
  disks: [
    {
      device: '/dev/sda',
      model: 'Disk',
      family: null,
      serial: 'S1',
      firmware: 'F1',
      sizeBytes: 16e12,
      rotationRate: 7200,
      passed: true,
      temperature: 34,
      powerOnHours: 1000,
      powerCycles: 10,
      reallocated: 0,
      pending: 0,
      uncorrectable: 0,
      crcErrors: 0,
      percentageUsed: null,
      spareAvailable: null,
      mediaErrors: null,
      unsafeShutdowns: null,
      criticalWarning: null,
      selfTests: [{ type: 'Short offline', status: 'Completed', passed: true, hours: 990 }, { type: null, status: null, hours: null }],
    },
    { device: '/dev/nvme0' },
  ],
  pools: [
    {
      name: 'pool',
      sizeBytes: 100,
      allocBytes: 40,
      freeBytes: 60,
      fragPct: 3,
      capacityPct: 40,
      health: 'ONLINE',
      state: 'ONLINE',
      vdevs: [{ name: 'mirror-0', state: 'ONLINE' }],
      scrub: { state: 'finished', startedAt: 1, endedAt: 2, examined: 3, errors: 0 },
    },
    { name: 'other', sizeBytes: 1, allocBytes: 0, freeBytes: 1, capacityPct: 0, health: 'ONLINE', scrub: null },
  ],
  datasets: [
    { name: 'pool/a', usedBytes: 1, snapshotBytes: 0, referencedBytes: 1, availableBytes: 9, mountpoint: '/a', snapshots: 4 },
  ],
  replication: [
    { source: 'pool/a', target: 'pool/b', sourceLatest: 's', sourceAt: 1, targetLatest: null, targetAt: null, targetSnapshots: 0, lagSeconds: null },
  ],
  generations: [{ id: 12, date: '2026-12-01', current: true }, { id: 11, date: '2026-11-30' }],
  kernel: '6.12.9',
  hardware: hardware(),
  failedUnits: [{ unit: 'x.service', description: null, activeState: 'failed', subState: 'failed' }],
  jobs: [{ timer: 't.timer', service: 't.service', nextAt: 5, lastAt: null, result: 'success', exitStatus: 0 }],
  ...over,
})
const deep = (f: Record<string, any>, at: (f: Record<string, any>) => void) => {
  const copy = structuredClone(f)
  at(copy)
  return copy
}

type Case = { name: string; site: unknown; facts: unknown }
const CASES: Case[] = [
  { name: 'both read', site: site(), facts: facts() },
  { name: 'the snapshot names no kernel', site: site(), facts: facts({ kernel: null }) },
  { name: 'the snapshot leaves the kernel out', site: site(), facts: deep(facts(), (f) => delete f.kernel) },
  { name: 'an empty kernel is a kernel', site: site(), facts: facts({ kernel: '' }) },
  { name: 'neither names a kernel', site: site({}, { kernel: '' }), facts: facts({ kernel: null }) },
  { name: 'no snapshot', site: site(), facts: null },
  { name: 'an older snapshot, no hardware', site: site(), facts: deep(facts(), (f) => delete f.hardware) },
  { name: 'an older snapshot, no lists', site: site(), facts: { kernel: '6.1.1', hardware: hardware() } },
  { name: 'a list that is null', site: site(), facts: facts({ disks: null }) },
  { name: 'a disk without a device', site: site(), facts: deep(facts(), (f) => delete f.disks[0].device) },
  { name: 'a size that is text', site: site(), facts: deep(facts(), (f) => (f.disks[0].sizeBytes = '16')) },
  { name: 'a self-test passed as text', site: site(), facts: deep(facts(), (f) => (f.disks[0].selfTests[0].passed = 'yes')) },
  { name: 'a pool without capacity', site: site(), facts: deep(facts(), (f) => delete f.pools[0].capacityPct) },
  { name: 'a scrub that is a list', site: site(), facts: deep(facts(), (f) => (f.pools[0].scrub = [])) },
  { name: 'a generation marked by text', site: site(), facts: deep(facts(), (f) => (f.generations[0].current = 'yes')) },
  { name: 'a job without a timer', site: site(), facts: deep(facts(), (f) => delete f.jobs[0].timer) },
  { name: 'a unit whose state is a number', site: site(), facts: deep(facts(), (f) => (f.failedUnits[0].activeState = 3)) },
  { name: 'a module rank as text', site: site(), facts: deep(facts(), (f) => (f.hardware.memory.modules[0].rank = '1')) },
  { name: 'no bios', site: site(), facts: deep(facts(), (f) => delete f.hardware.board.bios) },
  { name: 'memory modules null', site: site(), facts: deep(facts(), (f) => (f.hardware.memory.modules = null)) },
  { name: 'a snapshot that is a list', site: site(), facts: [] },
  { name: 'a snapshot that is not JSON', site: site(), facts: '{"kernel":' },
  { name: 'an enveloped snapshot', site: site(), facts: { daedalusExport: 1, schemaVersion: 7, generatedAt: '2026-12-17T00:00:00Z', data: facts() } },
  { name: 'an envelope whose clock is a number', site: site(), facts: { daedalusExport: 1, schemaVersion: 1, generatedAt: 5, data: facts() } },
  { name: 'an envelope without data', site: site(), facts: { daedalusExport: 1, schemaVersion: 1 } },
  { name: 'a lower-case legal name', site: site(), facts: facts({ hardware: hardware(board('micro-star international co., ltd', 'B')) }) },
  { name: 'the legal name inside a longer one', site: site(), facts: facts({ hardware: hardware(board('X Micro-Star International Co., Ltd. Y', 'B')) }) },
  { name: 'a company suffix', site: site(), facts: facts({ hardware: hardware(board('Gigabyte Technology Co., Ltd.', 'B650')) }) },
  { name: 'an LLC', site: site(), facts: facts({ hardware: hardware(board('Board Maker, llc', 'M')) }) },
  { name: 'an Inc without a comma', site: site(), facts: facts({ hardware: hardware(board('ASUSTeK COMPUTER INC.', 'M')) }) },
  { name: 'an Inc mid-name', site: site(), facts: facts({ hardware: hardware(board('Maker, Inc. Europe', 'M')) }) },
  { name: 'only a suffix', site: site(), facts: facts({ hardware: hardware(board(', Ltd', 'M')) }) },
  { name: 'an empty vendor', site: site(), facts: facts({ hardware: hardware(board('', 'M')) }) },
  { name: 'an empty vendor, no model', site: site(), facts: facts({ hardware: hardware(board('', null)) }) },
  { name: 'no vendor', site: site(), facts: facts({ hardware: hardware(board(null, 'M')) }) },
  { name: 'neither', site: site(), facts: facts({ hardware: hardware(board(null, null)) }) },
  { name: 'vendor only', site: site(), facts: facts({ hardware: hardware(board('Maker', null)) }) },
  { name: 'a vendor of non-ASCII', site: site(), facts: facts({ hardware: hardware(board('Fábrica, Ltd.', 'Ünï')) }) },
  { name: 'no site export', site: null, facts: facts() },
  { name: 'no site and no snapshot', site: null, facts: null },
  { name: 'a release with no code name', site: site({}, { codeName: '' }), facts: facts() },
  { name: 'no release', site: site({}, { release: '' }), facts: facts() },
  { name: 'no hostname key', site: deep(site(), (s) => delete s.hostname), facts: facts() },
  { name: 'a site without git', site: deep(site(), (s) => delete s.git), facts: facts() },
  { name: 'an enveloped site', site: { daedalusExport: 1, schemaVersion: 1, data: site() }, facts: facts() },
  { name: 'a site of schema 2', site: { daedalusExport: 1, schemaVersion: 2, data: site() }, facts: facts() },
  { name: 'a site that is not JSON', site: 'nope', facts: facts() },
]

const arg = process.argv[2]
if (arg === 'count') {
  process.stdout.write(String(CASES.length))
} else {
  const c = CASES[Number(arg)]
  const text = (v: unknown) => (v === null ? null : typeof v === 'string' ? v : JSON.stringify(v))
  const dir = '/tmp/case'
  rmSync(dir, { recursive: true, force: true })
  mkdirSync(`${dir}/export`, { recursive: true })
  const [siteText, factsText] = [text(c.site), text(c.facts)]
  if (siteText !== null) writeFileSync(`${dir}/export/site.json`, siteText)
  if (factsText !== null) writeFileSync(`${dir}/system.json`, factsText)
  process.env.EXPORT_DIR = `${dir}/export`
  process.env.HOST_FACTS_PATH = `${dir}/system.json`
  // The decoders log a broken file once; the recording is stdout alone.
  console.error = () => {}
  const { loadBoxHead } = await import('/w/app/src/lib/dashboard/box-head.ts')
  const reply = JSON.stringify(await loadBoxHead())
  process.stdout.write(JSON.stringify({ name: c.name, site: siteText, facts: factsText, reply }))
}
TS
