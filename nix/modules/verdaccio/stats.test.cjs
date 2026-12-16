'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const os = require('node:os');
const test = require('node:test');
const create = require('./assets/cached-packages/index.js');

test('disk counts share work but never access decisions', async (t) => {
  const storage = await fs.mkdtemp(path.join(os.tmpdir(), 'registry-stats-'));
  t.after(() => fs.rm(storage, { recursive: true, force: true }));
  async function add(name, files) {
    const base = path.join(storage, name);
    await fs.mkdir(base, { recursive: true });
    for (const file of files) await fs.writeFile(path.join(base, file), '{}');
  }
  await add('private', ['package.json', 'ignored.tgz']);
  await add('@demo/one', ['package.json', 'a.tgz', 'b.tgz']);
  await add('metadata', ['package.json']);
  await add('orphan', ['only.tgz']);
  await fs.symlink('../private/package.json', path.join(storage, 'orphan/package.json'));
  await fs.symlink('../private/ignored.tgz', path.join(storage, 'metadata/link.tgz'));
  await fs.mkdir(path.join(storage, 'metadata/dir.tgz'));
  const plugin = create({ ttl: 10 }, {
    config: { configPath: '/unused/config.yaml', storage },
    logger: { info() {}, error() {} },
  });
  let calls = 0;
  let stats;
  let fail = false;
  const app = { get(route, token, handler) {
    if (route === '/-/cached-packages/stats') stats = handler;
  } };
  plugin.register_middlewares(app, {
    webUIJWTmiddleware() {},
    allow_access({ packageName }, user, done) {
      done(null, user.admin || packageName === 'metadata');
    },
  }, {
    async getLocalDatabase() {
      calls++;
      if (fail) throw new Error('offline');
      return [{ name: 'private' }];
    },
    getPackage() { assert.fail('stats read full manifests'); },
  });
  const run = (admin) => new Promise((json, reject) => {
    stats({ remote_user: { admin } }, { json }, reject);
  });
  const [owner, guest] = await Promise.all([run(true), run(false)]);
  assert.equal(calls, 1);
  assert.deepEqual(owner, { published: 1, cached: 2, cachedVersions: 2,
    cachedWithTarball: 1, multiVersion: 1, total: 3 });
  assert.deepEqual(guest, { published: 0, cached: 1, cachedVersions: 0,
    cachedWithTarball: 0, multiVersion: 0, total: 1 });
  assert.deepEqual(await run(false), guest);
  assert.equal(calls, 1);
  const future = Date.now() + 11000;
  t.mock.method(Date, 'now', () => future);
  fail = true;
  await assert.rejects(run(true), /offline/);
  fail = false;
  await add('new', ['package.json']);
  assert.equal((await run(true)).total, 4);
  assert.equal(calls, 3);
});
