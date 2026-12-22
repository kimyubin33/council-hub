// Transient TLS endpoint for the seeded server. Bind and forward only on
// loopback. Forward bytes unchanged so HTTP and WebSocket upgrades both work.
import { spawnSync } from 'node:child_process'
import { X509Certificate } from 'node:crypto'
import { once } from 'node:events'
import { get } from 'node:https'
import { connect } from 'node:net'
import { createServer } from 'node:tls'
import { pathToFileURL } from 'node:url'

const host = '127.0.0.1'

function identity(openssl) {
  // Both outputs stay in this process. Only the public certificate goes to the APK.
  const pem = spawnSync(openssl, [
    'req', '-newkey', 'ec', '-pkeyopt', 'ec_paramgen_curve:prime256v1',
    '-nodes', '-x509', '-days', '1', '-subj', '/CN=CouncilUSB',
    '-addext', 'subjectAltName=IP:127.0.0.1',
    '-addext', 'basicConstraints=critical,CA:FALSE',
    '-keyout', '-'
  ], { windowsHide: true, timeout: 10000, encoding: 'ascii' })
  if (pem.status !== 0) throw new Error('Cannot create temporary TLS identity')
  const split = pem.stdout.indexOf('-----BEGIN CERTIFICATE-----')
  if (split <= 0) throw new Error('Missing temporary certificate')
  return { cert: pem.stdout.slice(split), key: pem.stdout.slice(0, split) }
}

export async function openTrial(port, openssl) {
  if (!Number.isInteger(port) || port < 1024 || port > 65535) throw new Error('Invalid trial port')
  const credentials = identity(openssl)
  const server = createServer(credentials, socket => {
    const api = connect({ host, port })
    socket.on('error', () => api.destroy())
    api.on('error', () => socket.destroy())
    socket.once('close', () => api.destroy())
    api.once('close', () => socket.destroy())
    socket.pipe(api).pipe(socket)
  })
  server.listen(0, host)
  await once(server, 'listening')
  const certificate = new X509Certificate(credentials.cert)
  return { server, port: server.address().port, cert: certificate.raw.toString('base64') }
}

async function start() {
  const [, , port, openssl, parent] = process.argv
  const trial = await openTrial(Number(port), openssl)
  const ca = new X509Certificate(Buffer.from(trial.cert, 'base64')).toString()
  const response = await new Promise((resolve, reject) => {
    const req = get({ host, port: trial.port, path: '/api/v1/ready', ca, agent: false }, resolve)
    req.on('error', reject)
    req.setTimeout(5000, () => req.destroy(new Error('Timeout')))
  })
  let body = ''
  for await (const chunk of response) {
    body += chunk
    if (body.length > 16384) throw new Error('Invalid response')
  }
  if (response.statusCode !== 200 || JSON.parse(body).status !== 'ready') throw new Error('Not ready')
  console.log(JSON.stringify({ port: trial.port, cert: trial.cert }))
  setInterval(() => {
    try { process.kill(Number(parent), 0) } catch { process.exit(0) }
  }, 3000).unref()
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  start().catch(() => {
    console.error('Could not start the USB test server. Check OpenSSL and the local seed server.')
    process.exit(1)
  })
}
