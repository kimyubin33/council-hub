import assert from 'node:assert/strict'
import { X509Certificate } from 'node:crypto'
import { once } from 'node:events'
import { createServer } from 'node:http'
import { get } from 'node:https'
import test from 'node:test'

import { openTrial } from './trial-server.mjs'

const host = '127.0.0.1'
function request(port, cert, upgrade = false) {
  const ca = new X509Certificate(Buffer.from(cert, 'base64')).toString()
  const headers = upgrade ? { Connection: 'Upgrade', Upgrade: 'websocket' } : {}
  return new Promise((resolve, reject) => {
    const req = get({ host, port, ca, headers, agent: false }, res => {
      res.resume()
      resolve(res.statusCode)
    })
    req.on('upgrade', (res, socket) => {
      socket.destroy()
      resolve(res.statusCode)
    })
    req.on('error', reject)
    req.setTimeout(3000, () => req.destroy(new Error('Timeout')))
  })
}

test('temporary certificate is tied to one local HTTP and WebSocket endpoint', async t => {
  const openssl = process.env.COUNCIL_TEST_OPENSSL || 'openssl'
  const api = createServer((req, res) => res.end('ok'))
  api.on('upgrade', (req, socket) => {
    socket.end('HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n')
  })
  api.listen(0, host)
  await once(api, 'listening')
  t.after(() => api.close())
  const first = await openTrial(api.address().port, openssl)
  t.after(() => first.server.close())
  const next = await openTrial(api.address().port, openssl)
  t.after(() => next.server.close())
  assert.equal(first.server.address().address, host)
  assert.notEqual(first.cert, next.cert)
  assert.equal(await request(first.port, first.cert), 200)
  assert.equal(await request(first.port, first.cert, true), 101)
  await assert.rejects(request(next.port, first.cert), { code: 'DEPTH_ZERO_SELF_SIGNED_CERT' })
  await assert.rejects(openTrial(0, openssl), /Invalid trial port/)
})
