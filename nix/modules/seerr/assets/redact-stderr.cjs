// Preloaded into seerr's node (NODE_OPTIONS=--require, see seerr.nix).
//
// seerr passes the *arr API key as a query parameter (`?apikey=`) and in
// axios's `params`. When an *arr call fails and the promise goes unhandled,
// Next.js's handler hands the whole AxiosError to console.error, and Node
// prints it: ~150 lines per failure carrying the key in `path`, `_currentUrl`,
// `params` and the raw request header block. That went to journald in
// plaintext (the Loki copy is redacted downstream, journald is not).
//
// So, before anything reaches stderr: an AxiosError becomes one line
// (message, method, URL with the key cut), and every other argument is
// redacted of anything that looks like a credential. Only console.error and
// console.warn are wrapped; seerr's own winston logger is untouched.
'use strict';

const util = require('node:util');

const SECRET =
  /((?:api[-_]?key|token|password|secret)["']?\s*[=:]\s*["']?)[^&"'\s,}\\]+/gi;
const redact = (s) => s.replace(SECRET, '$1<redacted>');

const compact = (arg) => {
  if (arg && arg.isAxiosError) {
    const c = arg.config || {};
    const url = redact(`${c.baseURL || ''}${c.url || ''}`);
    const method = String(c.method || '').toUpperCase();
    const status = arg.response ? ` status=${arg.response.status}` : '';
    return `AxiosError: ${arg.message} [${method} ${url}${status}]`;
  }
  if (typeof arg === 'string') return redact(arg);
  if (arg !== null && typeof arg === 'object') return redact(util.inspect(arg));
  return arg;
};

for (const method of ['error', 'warn']) {
  const original = console[method].bind(console);
  console[method] = (...args) => original(...args.map(compact));
}
