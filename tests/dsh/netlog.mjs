// Test only: loaded into DeepSeek Harness's Node process (NODE_OPTIONS=--import=file://…/netlog.mjs)
// to log what it tries to reach, from the inside: every outbound socket (name, address, port), every
// http(s) request and fetch (with its URL), every DNS lookup and every program it starts. It changes
// nothing and blocks nothing (netjail.py does the blocking). Writes JSON lines to $DSH_NETLOG.
import dc from 'node:diagnostics_channel'
import fs from 'node:fs'
import { createRequire, syncBuiltinESMExports } from 'node:module'

const out = process.env.DSH_NETLOG
const require = createRequire(import.meta.url)

function log(o) {
  if (!out) return
  try {
    fs.appendFileSync(out, JSON.stringify({ t: Date.now() / 1000, pid: process.pid, ...o }) + '\n')
  } catch {}
}

log({ k: 'start', argv: process.argv.slice(1, 4) })

dc.subscribe('net.client.socket', ({ socket }) => {
  socket.once('lookup', (err, address, family, host) => log({ k: 'lookup', host, address, err: err?.code }))
  socket.on('connectionAttempt', (ip, port) => log({ k: 'connect', ip, port }))
  socket.once('connect', () => {
    if (socket.remoteAddress) log({ k: 'connected', ip: socket.remoteAddress, port: socket.remotePort })
  })
})

dc.subscribe('undici:request:create', ({ request }) => log({ k: 'fetch', method: request.method, url: `${request.origin}${request.path}` }))
dc.subscribe('http.client.request.start', ({ request }) => {
  log({ k: 'http', method: request.method, url: `${request.protocol}//${request.host}${request.path}` })
})

const dns = require('node:dns')
const lookup = dns.lookup
dns.lookup = function (host, ...rest) {
  log({ k: 'dns', host })
  return lookup.call(this, host, ...rest)
}
const plookup = dns.promises.lookup
dns.promises.lookup = function (host, ...rest) {
  log({ k: 'dns', host })
  return plookup.call(this, host, ...rest)
}

const cp = require('node:child_process')
for (const name of ['spawn', 'execFile', 'exec', 'fork', 'spawnSync', 'execFileSync', 'execSync']) {
  const orig = cp[name]
  cp[name] = function (file, ...rest) {
    const args = Array.isArray(rest[0]) ? rest[0].slice(0, 6) : []
    log({ k: 'spawn', via: name, file: String(file).slice(0, 200), args: args.map(a => String(a).slice(0, 120)) })
    return orig.call(this, file, ...rest)
  }
}
syncBuiltinESMExports()
