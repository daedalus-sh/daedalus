// A model server that has no model: it answers the calls of Lemonade that are used, with words of
// its own. `slow` in a question gives a word a second. A model named in the file `gone` was removed.
import { appendFileSync, existsSync, readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { hostname } from 'node:os'

const at = process.env.STATE_DIRECTORY
// As somebody left it: open to the whole network, which its home has to take back.
const config = { host: '0.0.0.0', port: 13305, broadcast: true, allowed_origins: '' }
const gone = () => (existsSync(`${at}/gone`) ? readFileSync(`${at}/gone`, 'utf8') : '')
const MODELS = [
  { id: 'Meadow-4B-GGUF', labels: ['hot'], downloaded: true, size: 2.5, recipe: 'llamacpp' },
  { id: 'Pebble-Embed-GGUF', labels: ['embeddings'], downloaded: true, size: 0.1, recipe: 'llamacpp' },
]
const models = () => MODELS.filter((m) => !gone().includes(m.id))
const wait = (ms) => new Promise((done) => setTimeout(done, ms))

const server = createServer(async (request, answer) => {
  const json = (body, status = 200) => {
    answer.writeHead(status, { 'content-type': 'application/json', connection: 'close' })
    answer.end(JSON.stringify(body))
  }
  const path = request.url.replace('/api/v1/', '').split('?')[0]
  if (path === '/internal/config') return json(config)
  if (path === 'health') return json({ status: 'ok', version: '10.7.0', all_models_loaded: [] })
  if (path === 'models') return json({ object: 'list', data: models() })
  let text = ''
  for await (const more of request) text += more
  if (path === '/internal/set') {
    const before = config.host
    Object.assign(config, JSON.parse(text))
    json({ status: 'success' })
    if (config.host !== before) server.close(listen)
    return
  }
  if (!['chat/completions', 'embeddings'].includes(path)) return json({ error: 'no such call' }, 404)
  const asked = JSON.parse(text)
  if (!models().some((m) => m.id === asked.model)) return json({ error: { message: 'no such model' } }, 404)
  if (path === 'embeddings') return json({ object: 'list', data: [{ index: 0, embedding: [0.5, 0.25] }] })

  const last = asked.messages.at(-1).content
  const question = typeof last === 'string' ? last : last.map((p) => p.text ?? '').join(' ')
  appendFileSync(`${at}/asked`, `${question.replaceAll('\n', ' ').slice(0, 200)}\n`)
  const slow = question.includes('slow')
  const words = slow
    ? Array.from({ length: 90 }, (_, i) => `word${i + 1} `)
    : [`This is ${hostname()}. `, 'You asked: ', question.slice(0, 100)]
  if (!asked.stream)
    return json({ object: 'chat.completion', model: asked.model, choices: [{ index: 0, finish_reason: 'stop', message: { role: 'assistant', content: words.join('') } }] })
  answer.writeHead(200, { 'content-type': 'text/event-stream' })
  const say = (choice) =>
    answer.write(`data: ${JSON.stringify({ object: 'chat.completion.chunk', model: asked.model, choices: [{ index: 0, ...choice }] })}\n\n`)
  for (const content of words) {
    say({ delta: { content } })
    await wait(slow ? 1000 : 50)
  }
  say({ delta: {}, finish_reason: 'stop' })
  answer.end('data: [DONE]\n\n')
})
const listen = () => server.listen(13305, config.host)
listen()
