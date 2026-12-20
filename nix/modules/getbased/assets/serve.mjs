// Static server for the built getbased tree (upstream dist/). The dev-server
// carries the AI proxy, git-status and share endpoints the hosted app
// needs; none of them are wanted here, so this serves files, byte for byte,
// and nothing else. It holds no secret: the keys the app uses are typed into
// a browser once and carried between browsers by sync (getbased.nix header).
// Headers follow upstream vercel.json minus the umami and jsDelivr origins,
// the loopback Companion frame, the onion location and the MCP Link header
// (CSP: CONNECT below).
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';

const ROOT = '/srv/getbased';
const PORT = 8080;

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.webmanifest': 'application/manifest+json',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.ico': 'image/x-icon',
  '.woff2': 'font/woff2',
  '.woff': 'font/woff',
  '.ttf': 'font/ttf',
  '.wasm': 'application/wasm',
  '.txt': 'text/plain; charset=utf-8',
  '.xml': 'application/xml',
  '.pdf': 'application/pdf',
};

// The page may connect to this origin and the deployment's own services,
// and nowhere else: CONNECT_ORIGINS (space-separated, from nix) is the whole
// list. Upstream's `https: wss:` would let any feature — or any future
// release — reach any host; here the browser refuses instead. That also
// turns off what downloads from public CDNs (in-browser Whisper/Kokoro and
// the in-browser Knowledge Base), which this deployment serves from the box.
const CONNECT = (process.env.CONNECT_ORIGINS || '').trim();
if (!/^[\w:/.\- ]+$/.test(CONNECT)) throw new Error('CONNECT_ORIGINS is missing or malformed');

const SECURITY = {
  'Content-Security-Policy':
    "default-src 'self'; script-src 'self' 'wasm-unsafe-eval' blob:; " +
    "style-src 'self' 'unsafe-inline'; font-src 'self'; " +
    `connect-src 'self' ${CONNECT}; ` +
    "img-src 'self' data: blob:; worker-src 'self' blob:; manifest-src 'self'; " +
    "frame-src 'none'; object-src 'none'; base-uri 'self'; form-action 'self'",
  'X-Content-Type-Options': 'nosniff',
  'X-Frame-Options': 'DENY',
  'Referrer-Policy': 'strict-origin-when-cross-origin',
  'Cross-Origin-Opener-Policy': 'same-origin',
  'Cross-Origin-Embedder-Policy': 'credentialless',
};

function resolve(pathname) {
  if (pathname === '/app' || pathname === '/app/') return 'index.html';
  const rel = path.posix.normalize(pathname).replace(/^\/+/, '');
  if (rel === '' || rel.startsWith('..')) return null;
  // No dotfiles, except the .well-known tree upstream publishes.
  if (rel.split('/').some((s) => s.startsWith('.') && s !== '.well-known')) return null;
  return rel;
}

function cacheControl(rel) {
  if (/^_app\/immutable\//.test(rel) || /^js\/bundle-.*\.js$/.test(rel)) {
    return 'public, max-age=31536000, immutable';
  }
  if (rel === 'getbased-companion.mjs') return 'no-store';
  return 'no-cache';
}

// One JSON line per request that did not succeed, plus startup: what the
// dashboard's log panel shows. Successful hits and health probes stay out,
// so a quiet log means a working app. The path only, never the query.
function log(event, fields = {}) {
  console.log(JSON.stringify({ ts: new Date().toISOString(), event, ...fields }));
}

http
  .createServer((req, res) => {
    res.on('finish', () => {
      if (res.statusCode >= 400) {
        log('request.failed', {
          method: req.method,
          path: String(req.url).split('?')[0],
          status: res.statusCode,
        });
      }
    });
    let pathname;
    try {
      pathname = decodeURIComponent(new URL(req.url, 'http://x').pathname);
    } catch {
      res.writeHead(400).end();
      return;
    }
    if (req.method !== 'GET' && req.method !== 'HEAD') {
      res.writeHead(405, { Allow: 'GET, HEAD' }).end();
      return;
    }
    if (pathname === '/healthz') {
      res.writeHead(200, { 'Content-Type': 'text/plain' }).end('ok');
      return;
    }
    if (pathname === '/') {
      res.writeHead(302, { Location: '/app' }).end();
      return;
    }
    const rel = resolve(pathname);
    const file = rel && path.join(ROOT, rel);
    let stat;
    try {
      stat = file && fs.statSync(file);
    } catch {
      stat = null;
    }
    if (!stat || !stat.isFile()) {
      res.writeHead(404, { 'Content-Type': 'text/plain', ...SECURITY }).end('not found');
      return;
    }
    res.writeHead(200, {
      'Content-Type': MIME[path.extname(file).toLowerCase()] || 'application/octet-stream',
      'Content-Length': stat.size,
      'Cache-Control': cacheControl(rel),
      ...SECURITY,
    });
    if (req.method === 'HEAD') {
      res.end();
      return;
    }
    fs.createReadStream(file)
      .on('error', (error) => {
        log('read.failed', { path: rel, error: String(error) });
        res.destroy();
      })
      .pipe(res);
  })
  .listen(PORT, '0.0.0.0', () => log('server.started', { port: PORT, root: ROOT }));
