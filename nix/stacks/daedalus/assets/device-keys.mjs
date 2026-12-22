// Loaded by Node before the pinned wg-easy entrypoint. No database changes,
// filesystem writes, new listener or authentication path. Refuse bundle drift.
import { readFileSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { pathToFileURL } from 'node:url'
import { createHash, createPublicKey, diffieHellman, generateKeyPairSync } from 'node:crypto'

export function validPeer(value) {
  if (typeof value !== 'string' || !/^[A-Za-z0-9+/]{43}=$/.test(value)) return false
  const bytes = Buffer.from(value, 'base64')
  if (bytes.toString('base64') !== value || (bytes[31] & 128)) return false
  // Reject alternate encodings and low-order points before allocation.
  if (BigInt('0x' + Buffer.from(bytes).reverse().toString('hex')) >= (1n << 255n) - 19n) return false
  try {
    const publicKey = createPublicKey({format:'jwk', key:{kty:'OKP', crv:'X25519', x:bytes.toString('base64url')}})
    const {privateKey} = generateKeyPairSync('x25519')
    const shared = diffieHellman({privateKey, publicKey})
    const ok = shared.some(b => b !== 0)
    shared.fill(0)
    return ok
  } catch {
    return false
  }
}

// wg-easy flushes its iptables chain during every rebuild. Keep device peers
// restricted independently throughout that interval, including local INPUT.
// Replace the whole table in one nft transaction before writing wg0.conf.
import {spawnSync} from 'node:child_process'
import {isIPv4} from 'node:net'

// While the kernel peer set is changing, quarantine both the old and the
// new device addresses. This includes a device address recycled by a legacy
// client. A failed sync keeps the quarantine until a successful reconciliation.
let previous = new Set()
export function deviceRules(iface, clients, ipv6) {
  const fail = () => { throw Error('Invalid device confinement policy') }
  if (ipv6 || iface.name !== 'wg0') fail()
  const table = 'inet daedalus_device'
  const lines = ['add table '+table, 'flush table '+table]
  const seen = new Set()
  for (const hook of ['input','forward']) {
    lines.push(`add chain ${table} ${hook} { type filter hook ${hook} priority -5; policy accept; }`)
    const from = `add rule ${table} ${hook} iifname "wg0"`
    for (const client of clients) {
      if (!client.enabled || client.privateKey) continue
      const ip = client.ipv4Address
      if (!isIPv4(ip)) fail()
      if (hook === 'input') {
        if (seen.has(ip)) fail()
        seen.add(ip)
      }
      const src = `${from} ip saddr ${ip}`
      if (!iface.firewallEnabled || client.privateKey !== '' || client.serverAllowedIps?.length ||
          client.allowedIps?.length !== 1 || !client.allowedIps[0].endsWith('/32') ||
          !isIPv4(client.allowedIps[0].slice(0,-3)) || !client.firewallIps?.length) fail()
      if (hook === 'input') continue
      // Rebuild the permitted profile from immutable host settings on
      // each sync and startup. Never trust arbitrary vendor firewall rows.
      const {DAEDALUS_PEER_TARGET:target, DAEDALUS_PEER_ALIAS:alias,
        DAEDALUS_PEER_LINK:link, DAEDALUS_PEER_SESSION:session} = process.env
      const port = value => /^[1-9][0-9]{0,4}$/.test(value) && Number(value) <= 65535
      if (!isIPv4(target) || !isIPv4(alias) || target === alias || !port(link) || !port(session) ||
          new Set([link,session,'443']).size !== 3 || client.allowedIps[0] !== target+'/32') fail()
      const kind = /^(dd|dv)-[0-9a-f]{28}$/.exec(client.name)?.[1]
      if (!kind) fail()
      const expected = [alias+':'+link+'/tcp',
        kind === 'dd' ? alias+':'+session+'/tcp' : target+':443/tcp']
      if (!Array.isArray(client.firewallIps) || client.firewallIps.length !== expected.length ||
          expected.some((entry,i)=>client.firewallIps[i] !== entry)) fail()
      for (const entry of client.firewallIps) {
        const match = /^([0-9.]+):([1-9][0-9]{0,4})\/tcp$/.exec(entry)
        if (!match || !isIPv4(match[1]) || Number(match[2])>65535) fail()
        lines.push(`${src} ct original ip daddr ${target} ct original proto-dst ${match[2]} ip daddr ${match[1]} tcp dport ${match[2]} return`)
      }
    }
    for (const ip of seen) lines.push(from+' ip saddr '+ip+' counter drop')
  }
  return lines.join('\n')+'\n'
}

function install(rules) {
  const applied = spawnSync('/usr/sbin/nft',['-f','-'],{input:rules,stdio:['pipe','ignore','ignore']})
  if (applied.status !== 0) throw Error('Device firewall installation failed')
}

export function protectionPlan(iface,clients,ipv6,old) {
  const current = new Set(clients.filter(c=>c.enabled && c.privateKey==='').map(c=>c.ipv4Address))
  if (!old.size && !current.size) return
  const active = deviceRules(iface,clients,ipv6)
  const pending = new Set([...old,...current])
  const locked = deviceRules(iface,[],ipv6) + [...pending].flatMap(ip =>
    ['input','forward'].map(hook =>
      `add rule inet daedalus_device ${hook} iifname "wg0" ip saddr ${ip} counter drop\n`
    )).join('')
  return {pending,current,locked,active}
}

export function protectDevices(iface,clients,ipv6) {
  const plan = protectionPlan(iface,clients,ipv6,previous)
  if (!plan) return
  install(plan.locked)
  previous = plan.pending
  return () => {
    install(plan.active)
    previous = plan.current
  }
}

function once(input, from, to) {
  const parts = input.split(from)
  if (parts.length !== 2) throw Error('Unsupported wg-easy bundle, review device key patch')
  return parts.join(to)
}
const chunks = '/app/server/chunks/'
const expected = {
  'routes/api/client/index.delete.mjs':'d603ce4e6201c2eb4f87bfaf56731d18c3bb5eede5d3a1c51e90def378863a8a',
  'routes/api/index.get.mjs':'9df135b271b744fbfd8016b93c360dd50d10e5906de72da6d87a20346fb366d6',
  '_/types4.mjs':'2944743d9127c98115211a2b9b51e27831e318a1264037c9c009c74ebfe33482',
  'routes/api/index.post.mjs':'e3320342f21143220516b191f8b1ba1322b2cceef9079d9c61bd49bd86241a69',
  'nitro/nitro.mjs':'532e212a26c89415f61ab9e88b9f94504abcf500d70d4c03ea89b55ee9a4bda4',
}
const sources = new Map()
function patch(path, change) {
  const url = pathToFileURL(chunks + path)
  const source = readFileSync(url,'utf8')
  if (createHash('sha256').update(source).digest('hex') !== expected[path])
    throw Error('Unexpected wg-easy bundle, review device key patch')
  sources.set(url.href, change(source))
}
// Administrator-only kernel readback. A failed sync can remove a database
// row while leaving a quarantined peer in the live WireGuard interface.
export function kernelPeer(key) {
  if (!validPeer(key)) throw Error('Invalid peer')
  const result = spawnSync('/usr/bin/wg',['show','wg0','peers'],{
    encoding:'utf8',timeout:1000,maxBuffer:262144,stdio:['ignore','pipe','ignore']
  })
  if (result.status !== 0) throw Error('Cannot verify peer')
  return {present:result.stdout.split(/\s+/).includes(key)}
}
patch('routes/api/index.get.mjs', text => once(text,
  'return WireGuard.getAllClients({ filter, sort });',
  `if(event.node.req.headers['x-daedalus-inventory']==='1') {
        return {inventory:await WireGuard.legacyInventory()};
      }
      const peer = event.node.req.headers['x-daedalus-peer'];
      if (peer !== undefined) return (await import('/device-keys.mjs')).kernelPeer(peer);
      return WireGuard.getAllClients({ filter, sort });`))
// The normal numeric route keeps its vendor behavior. A dedicated nonnumeric
// path fails closed even on an unpatched build. The compare is in the DELETE,
// not only in the permission check which runs before the awaited mutation.
patch('routes/api/client/index.delete.mjs', text => once(text,
  'async ({ event, checkPermissions }) => {',
  `async ({ event, user, checkPermissions }) => {
    if (event.context.params.clientId === 'conditional') {
      const { z: roles } = await import('../../../nitro/nitro.mjs');
      const { validPeer } = await import('/device-keys.mjs');
      const { isIPv4 } = await import('node:net');
      const headers = event.node.req.headers;
      const raw = headers['x-daedalus-client'];
      const id = Number(raw);
      const address = headers['x-daedalus-address'];
      const key = headers['x-daedalus-peer'];
      const kind = headers['x-daedalus-kind'];
      const name = headers['x-daedalus-name'];
      const fail = () => {throw Object.assign(new Error('Peer conflict'), { statusCode:409 })};
      if (user.role !== roles.ADMIN || !Number.isSafeInteger(id) || id < 1 || String(id) !== raw ||
          !isIPv4(address) || !validPeer(key) ||
          !(kind === 'legacy' && name === undefined || kind === 'device' && /^(?:dd|dv)-[0-9a-f]{28}$/.test(name))) fail();
      const client = await provider.clients.get(id);
      if (!client) fail();
      checkPermissions(client);
      if (!await provider.clients.withdraw(id,address,key,name)) fail();
      await WireGuard.saveConfig();
      return { removed:true };
    }`))
patch('_/types4.mjs', text => once(text,
  'const ClientCreateSchema = z.object({\n  name,\n  expiresAt\n});',
  `import { validPeer as validDevicePeer } from '/device-keys.mjs';
const ClientCreateSchema = z.object({
  name,
  expiresAt,
  publicKey: z.string().refine(validDevicePeer).optional(),
  privateKey: z.never().optional()
});`))
patch('routes/api/index.post.mjs', text => once(once(text,
  'const { name, expiresAt } = await readValidatedBody(',
  'const { name, expiresAt, publicKey } = await readValidatedBody('),
  'provider.clients.create({ name, expiresAt })',
  'provider.clients.create({ name, expiresAt, publicKey })'))
patch('nitro/nitro.mjs', text => {
  text = once(text, 'class WireGuard {', `import {protectDevices} from '/device-keys.mjs'
class WireGuard {
  #pending = Promise.resolve();
  #afterSync;
  async legacyInventory() {
    const clients = await provider.clients.getAll();
    return clients.map(c => ({ id:c.id, peer:c.publicKey, address:c.ipv4Address,
      legacy:typeof c.privateKey === 'string' && c.privateKey.length > 0 }));
  }
`)
  text = once(text, 'async saveConfig() {', `async saveConfig() {
    const save = this.#pending.then(() => this.#saveSerial())
    this.#pending = save.catch(() => {})
    return save
  }
  async #saveSerial() {`)
  text = once(text, 'const hooks = await provider.hooks.get();\n    const result = [];',
    `const hooks = await provider.hooks.get();
    this.#afterSync = protectDevices(wgInterface, clients, !WG_ENV.DISABLE_IPV6);
    const result = [];`)
  text = once(text, 'await wg.sync(wgInterface.name);', `await wg.sync(wgInterface.name);
    this.#afterSync?.();
    this.#afterSync = undefined;`)
  text = once(text, 'class ClientService {', `class ClientService {
  async withdraw(id,address,key,name) {
    const client = client$1;
    const match = name === undefined
      ? sql\`\${client.privateKey} <> ''\`
      : and(eq(client.name,name),eq(client.privateKey,''));
    const deleted = await this.#db.delete(client).where(and(eq(client.id,id),
      eq(client.ipv4Address,address),eq(client.publicKey,key),match))
      .returning({ id:client.id }).execute();
    return deleted.length === 1 && deleted[0].id === id;
  }`)
  const create = `async create({ name, expiresAt }) {
    const privateKey = await wg.generatePrivateKey();
    const publicKey = await wg.getPublicKey(privateKey);`
  text = once(text, create, `async create({ name, expiresAt, publicKey: deviceKey }) {
    const privateKey = deviceKey === undefined ? await wg.generatePrivateKey() : "";
    const publicKey = deviceKey === undefined ? await wg.getPublicKey(privateKey) : deviceKey;`)
  text = once(text, 'const ipv4Cidr = parseCidr(clientInterface.ipv4Cidr);',
    `if (deviceKey !== undefined && (clientInterface.publicKey === deviceKey ||
        clients.some(c => c.publicKey === deviceKey))) throw Object.assign(new Error("Peer key already in use"), {statusCode:409});
      const ipv4Cidr = parseCidr(clientInterface.ipv4Cidr);`)
  // A device already knows its private key. Never enable the pending peer
  // until the controller has applied and read back the confinement policy.
  text = once(text, 'serverAllowedIps: [],\n        enabled: true',
    'serverAllowedIps: [],\n        enabled: deviceKey === undefined')
  return once(text, 'PrivateKey = ${client.privateKey}',
    '${client.privateKey === "" ? "# DevicePublicKey = " + client.publicKey : "PrivateKey = " + client.privateKey}')
})
registerHooks({
  load(url, context, next) {
    if (!sources.has(url)) return next(url,context)
    return {format:'module', shortCircuit:true, source:sources.get(url)}
  }
})
