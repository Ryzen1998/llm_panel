// LocalLM's gate inside DeepSeek Harness (dsh), loaded from a --patch row that LocalLM writes
// at each start (src/dsh/gate.rs). Every tool call of every session (subagents included), every
// question to the user and every sandbox escalation goes to LocalLM over its socket, and a call
// runs only on its explicit yes. Fails closed: no LocalLM, a closed socket, an unreadable
// answer, or any error is a no. Only node: builtins (bare imports don't resolve outside dsh's own
// profile folder). It also gives dsh its web search, which LocalLM does, and has LocalLM shorten the
// long web pages dsh fetches.
import { createConnection } from 'node:net'
import { randomUUID } from 'node:crypto'

export const name = 'llm-panel-gate'

const NO_PANEL = 'LocalLM is not answering, so this tool call was not run. Do not retry it.'
const NO_MODEL = 'LocalLM is not answering, so this was not sent to the model.'
const NO_SEARCH = 'LocalLM is not answering, so nothing was searched. Do not retry it.'
const NO_ANSWER = 'LocalLM could not answer this question.'

export function apply(ctx, config) {
  const pending = new Map() // id -> settle(answer)
  let sock = null
  let up = false
  let buffer = ''

  const failAll = () => {
    up = false
    for (const settle of pending.values()) settle(null)
    pending.clear()
  }
  const send = (msg) => {
    if (!sock || sock.destroyed || !up) return false
    try {
      sock.write(JSON.stringify(msg) + '\n')
      return true
    } catch {
      return false
    }
  }

  // Node opens its debugger on SIGUSR1, and any program of the user's can send it, the agent's too:
  // whoever debugs dsh can answer for this gate and read the keys it passes on. Taken here, it does
  // nothing.
  process.on('SIGUSR1', () => {})

  ctx.effect(() => {
    sock = createConnection(String(config.socket))
    sock.setEncoding('utf8')
    sock.on('connect', () => {
      up = true
      send({ type: 'hello', nonce: String(config.nonce), pid: process.pid })
    })
    sock.on('data', (chunk) => {
      buffer += chunk
      for (let i; (i = buffer.indexOf('\n')) >= 0;) {
        const line = buffer.slice(0, i)
        buffer = buffer.slice(i + 1)
        let msg
        try {
          msg = JSON.parse(line)
        } catch {
          continue
        }
        // Stop: it comes ahead of the answers to what waits, so the turn ends as stopped and not by one
        // of them. (`ping`: LocalLM asks whether dsh still answers.)
        if (typeof msg?.stop === 'string') {
          let done
          try { done = stop(msg) } catch (e) { done = { error: String(e?.message ?? e) } }
          send({ type: 'stopped', id: msg.id, session: msg.stop, ...done })
          continue
        }
        // messages the dsh before this one left unread: which of them it still has, unless the agent is
        // at work (then it's about to read them)
        if (typeof msg?.unread === 'string') {
          let queued = null
          try {
            const agent = ctx.get('agents')?.get(msg.unread)
            if (agent && agent.status !== 'running') queued = [...agent.inbox.nextStep, ...agent.inbox.nextTurn].filter((m) => m.source?.kind === 'user').map((m) => ({ id: m.id, content: m.content }))
          } catch {}
          send({ type: 'stopped', id: msg.id, queued })
          continue
        }
        // the user has these back
        if (typeof msg?.drop === 'string') {
          let dropped = 0
          try {
            const inbox = ctx.get('agents')?.get(msg.drop)?.inbox
            for (const id of Array.isArray(msg.ids) ? msg.ids : []) if (inbox?.remove(id)) dropped++
          } catch {}
          send({ type: 'stopped', id: msg.id, dropped })
          continue
        }
        // a new Code screen asks who is at work
        if (msg?.helpers === true) {
          tellHelpers()
          continue
        }
        // Stop on subagents' own rows
        if (Array.isArray(msg?.stop_helpers)) {
          try { stopSome(new Set(msg.stop_helpers.map(String))) } catch (e) {
            try { ctx.logger?.warn(`llm-panel-gate: a subagent wasn't stopped: ${e?.message}`) } catch {}
          }
          continue
        }
        if (msg?.ping === true) {
          send({ type: 'stopped', id: msg.id })
          continue
        }
        const settle = msg && pending.get(msg.id)
        if (settle) {
          pending.delete(msg.id)
          settle(msg)
        }
      }
    })
    sock.on('error', () => {}) // 'close' follows
    sock.on('close', failAll) // every waiting call gets a no, and so does every later one
    return () => {
      try { sock.destroy() } catch {}
      failAll()
    }
  }, 'llm-panel-gate: socket')

  // Stop of a session's task, all of it in one go, so nothing comes in between: its turn, what it was
  // sent and hasn't read, its subagents. dsh's own cancel (`session/cancel`) leaves the last two: the
  // messages go to the model later, and a subagent's result starts a new turn.
  // `take`: the user's messages that go back to the composer if the model hasn't had them. Nothing can
  // enter the conversation after the cancel, so which those are is final here. `also`: the sessions
  // this one was rewound from, whose subagents may still be at it.
  const open = new Map() // session -> the number of the turn it's in
  const taken = new Map() // agent -> the messages it took for a step and that aren't in its conversation yet
  const ending = new Map() // session -> its subagents end: a promise
  const told = new Set() // calls of subagents that had a card: LocalLM hears how each ended
  const NEWS = ['subagent-settled', 'tool-jobs'] // what dsh tells the agent of its subagents and commands
  ctx.on('session/event', (session, event) => {
    if (event.type === 'turn/start') open.set(session.id, event.data.turn)
    else if (event.type === 'turn/end') open.delete(session.id)
    else if (event.type === 'user/message') {
      const agent = ctx.get('agents')?.get(session.id)
      if (taken.has(agent)) taken.set(agent, taken.get(agent).filter((m) => m.id !== event.data.id))
    } else if (event.type === 'tool/result' && told.size) {
      const m = event.data.message
      const key = `${session.id} ${m?.toolCallId}`
      if (!told.delete(key)) return
      const text = (Array.isArray(m.content) ? m.content : []).map((b) => (b?.type === 'text' ? b.text : '')).join('')
      send({ type: 'helper_result', sessionId: session.id, callId: m.toolCallId, error: m.isError === true, text: text.slice(0, 100000) })
    }
  }, { global: true })
  ctx.on('agent/inbox/claimed', ({ agent, message }) => {
    if (NEWS.includes(message.source?.kind) || message.source?.kind === 'user') taken.set(agent, [...(taken.get(agent) ?? []), message])
  }, { global: true })
  ctx.on('agent/status', ({ agent, status }) => {
    if (status === 'running') taken.delete(agent)
  }, { global: true })
  ctx.on('agent/disposed', ({ agent }) => {
    taken.delete(agent)
    open.delete(agent.id)
  }, { global: true })
  const stop = ({ stop: id, take, also }) => {
    const agents = ctx.get('agents')
    const mine = new Set(Array.isArray(take) ? take.map(String) : [])
    const roots = [id, ...(Array.isArray(also) ? also.map(String) : [])].map((i) => agents?.get(i)).filter(Boolean)
    const turn = open.get(id) ?? null
    const unread = new Set()
    for (const agent of roots) {
      // what dsh has to tell the agent stays for the next message, without starting a turn. (A goal's
      // next round doesn't: dsh pauses the goal when its round is taken away.)
      const all = [...(taken.get(agent) ?? []), ...agent.inbox.nextStep, ...agent.inbox.nextTurn]
      const back = (m) => m.source?.rpcId && mine.has(String(m.source.rpcId))
      const keep = all.filter((m) => !back(m) && m.source?.kind !== 'goal')
      for (const m of all) if (back(m)) unread.add(String(m.source.rpcId))
      taken.delete(agent)
      agent.cancel({ kind: 'user' }) // empties the inbox and forgets what would wake the agent
      for (const m of keep) agent.inject(m)
    }
    try {
      if (roots.length) endHelpers(id, roots)
    } catch (e) { // (the turn is stopped all the same, and what was unread must be told)
      ctx.logger?.warn(`llm-panel-gate: subagents weren't stopped: ${e?.message}`)
    }
    return { turn, unread: [...unread] }
  }
  // dsh's own way to end a tree of subagents: also those being made and those of subagents. While it
  // does, their last words reach the agent without waking it. It's meant for a session that closes, so
  // dsh takes no new subagents afterwards; that is taken back once they're gone.
  const endHelpers = (id, roots) => {
    const helpers = ctx.get('subagents')
    if (!helpers) return
    const gone = Promise.resolve(helpers.drainDescendants(roots)).catch((e) => {
      try { ctx.logger?.warn(`llm-panel-gate: subagents didn't end: ${e?.message}`) } catch {}
    }).then(() => {
      if (ending.get(id) !== gone) return // (stopped again meanwhile: that one's end counts)
      ending.delete(id)
      for (const root of roots) helpers.manager?.closingRoots?.delete(root)
      send({ type: 'helpers_gone', session: id })
    })
    ending.set(id, gone)
  }
  // The subagents at work, for LocalLM's Running list: from dsh's word that one started (or was woken by a
  // message) until it's gone. The whole list goes at each change. A subagent's end wakes its agent
  // before dsh says it's gone, so there is no moment with neither.
  const helpers = new Map() // session -> { id, root, label, at }
  const tellHelpers = (gone) => send({ type: 'helpers', list: [...helpers.values()], ...(gone ? { gone } : {}) })
  ctx.on('subagent/start', (info) => {
    const manager = ctx.get('subagents')?.manager
    const id = String(info.id)
    const parent = String(info.parentSessionId)
    let root, label
    try { root = manager?.resident?.get(info.id)?.root?.id } catch {}
    try { label = manager?.host?.identityOf(ctx.get('agents')?.get(info.id)?.session)?.label } catch {}
    helpers.set(id, { id, root: String(root ?? helpers.get(parent)?.root ?? parent), label: String(label ?? ''), at: Date.now() })
    tellHelpers()
  }, { global: true })
  ctx.on('subagent/end', (info) => {
    for (const key of told) if (key.startsWith(`${info.id} `)) told.delete(key)
    const h = helpers.get(String(info.id))
    if (!h) return
    helpers.delete(h.id)
    tellHelpers({ id: h.id, how: info.stopReason === 'completed' ? 'finished' : info.stopReason === 'aborted' || ending.has(h.root) ? 'stopped' : 'failed' })
  }, { global: true })
  // Ends these subagents, each with those it started itself. Their agent is told and goes on with the
  // others' results, in a turn by itself if it's idle. When none is left at work it's a Stop like the
  // composer's: nothing starts, and the agent hears of it with the next message.
  const ended = new WeakSet() // those a Stop ends
  const stopSome = (ids) => {
    const manager = ctx.get('subagents')?.manager
    const all = [...(manager?.resident?.values() ?? [])]
    for (const root of new Set(all.map((a) => a.root))) {
      const tree = all.filter((a) => a.root === root)
      const mine = tree.filter((a) => ids.has(String(a.childId)) || a.ancestors.some((i) => ids.has(String(i))))
      if (!mine.length) continue
      for (const a of mine) ended.add(a)
      if (tree.every((a) => ended.has(a))) endHelpers(root.id, [root])
      else for (const a of mine) Promise.resolve(manager.dispose(a)).catch(() => {})
    }
  }

  // A new turn's subagents (the session's own agent asks for them) wait until the stopped ones are gone (a moment).
  const HELPERS = ['subagent', 'subagent_fork', 'send_message']
  const ENDING_WAIT = 10000
  const helpersGone = async (exec) => {
    const gone = HELPERS.includes(exec.name) ? ending.get(exec.agent?.id) : undefined
    if (gone) await Promise.race([gone, new Promise((r) => setTimeout(r, ENDING_WAIT))])
  }

  // One request to LocalLM: its answer, `null` when there is none (no panel, the socket closed),
  // or `{ cancelled: true }` when the turn was stopped first.
  const ask = (request, signal) => new Promise((resolve) => {
    if (signal?.aborted) return resolve({ cancelled: true })
    const id = randomUUID()
    let onAbort = null
    pending.set(id, (answer) => {
      if (onAbort) signal.removeEventListener('abort', onAbort)
      resolve(answer)
    })
    if (signal) {
      onAbort = () => {
        pending.delete(id)
        send({ type: 'cancel', id })
        resolve({ cancelled: true })
      }
      signal.addEventListener('abort', onAbort, { once: true })
    }
    if (!send({ ...request, id })) {
      pending.delete(id)
      if (onAbort) signal.removeEventListener('abort', onAbort)
      resolve(null)
    }
  })

  const sessionOf = (agent) => {
    const header = agent?.session?.header
    let cwd = header?.cwd
    try {
      const wd = ctx.get('workingDirectory')
      const now = wd && agent?.session ? wd.get(agent.session) : undefined
      if (typeof now === 'string') cwd = now
    } catch {}
    return {
      sessionId: agent?.id,
      parentSession: header?.parentSession,
      origin: header?.origin,
      cwd,
    }
  }

  // The tools LocalLM always refuses aren't offered to the model, subagents' included: their
  // descriptions would only take room in every prompt. Only that: a call to one still comes through
  // the hook below and gets its no, so an agent this fails for is no less guarded.
  const hide = Array.isArray(config.hide) ? config.hide.map(String) : []
  ctx.on('agent/created', ({ agent }) => {
    try {
      if (hide.length) agent.ctx.get('tools').restrict({ deny: hide })
    } catch (e) {
      try { ctx.logger?.warn(`llm-panel-gate: couldn't hide tools: ${e?.message}`) } catch {}
    }
  })

  // ask_user_question doesn't say which of its calls a question is of: the calls that ran, until then.
  const askers = [] // { agent, callId, first }
  const firstOf = (questions) => String(questions?.[0]?.question ?? '')
  const askerOf = (req) => {
    const i = askers.findIndex((a) => a.agent === req.agent?.id && a.first === firstOf(req.questions))
    return i < 0 ? undefined : askers.splice(i, 1)[0].callId
  }

  // Every tool call, before it runs: allowed only on LocalLM's yes.
  ctx.on('tools/pre-execute', async (exec, next) => {
    if (exec.name === 'ask_user_question') {
      askers.push({ agent: exec.agent?.id, callId: exec.callId, first: firstOf(exec.arguments?.questions) })
      if (askers.length > 20) askers.shift()
    }
    let answer
    try {
      answer = await ask({
        type: 'pre_tool',
        tool: exec.name,
        args: exec.arguments,
        callId: exec.callId,
        rootCallId: exec.rootCallId,
        host: exec.host?.id,
        ...sessionOf(exec.agent),
        ...(exec.host?.cwd ? { cwd: exec.host.cwd } : {}),
      }, exec.signal)
    } catch {
      answer = null
    }
    if (answer?.cancelled) return { kind: 'cancel' }
    if (answer?.allow !== true) {
      return { kind: 'deny', reason: String(answer?.reason || NO_PANEL) }
    }
    if (answer.tell === true) told.add(`${exec.agent?.id} ${exec.callId}`)
    await helpersGone(exec)
    return next() // dsh's own listeners and guards still run
  }, { prepend: true })

  // Every request to a model, before it is sent: LocalLM says whether it may go to that model now
  // (the one of the session's mode), titles, summaries and subagents included. Its yes brings the
  // API key, if the model has one: kept here only while that request runs, and put on it only when
  // it goes to the address LocalLM named. So no key is in dsh's settings, files or environment.
  const keys = new Map() // request -> { base, header, value }
  const requestKey = (r) => JSON.stringify([r.sessionId ?? '', r.provider, r.model, r.purpose ?? ''])
  ctx.on('llm-pi-ai/request-headers', (request, headers, next) => {
    const k = keys.get(requestKey(request))
    if (k && String(request.baseURL).replace(/\/+$/, '') === k.base) headers.set(k.header, k.value)
    return next()
  }, { global: true })
  // A step's model is fixed when dsh prepares it, a moment before its request. When the user picks
  // another in that moment, LocalLM refuses the request and names the model in use now (`now`): the
  // same step is taken again with that one, once dsh has it too. (dsh reads this object again for
  // each try of a step.) The model before never gets the request.
  const prepared = new WeakMap() // agent -> the step's model selection
  const moved = new Map() // session -> the model in use now
  const MOVED_WAIT = 5000
  ctx.on('agent/pre-step', (step, next) => {
    if (step.agent && step.modelSelection) prepared.set(step.agent, step.modelSelection)
    return next()
  }, { prepend: true })
  const lead = (agent) => { // the session's own agent, for a subagent's
    const agents = ctx.get('agents')
    for (let i = 0; i < 16; i++) {
      const parent = agent?.session?.header?.parentSession
      const up = parent && agent.session.header.origin === 'subagent' ? agents?.get(parent) : undefined
      if (!up) return agent
      agent = up
    }
    return agent
  }
  ctx.on('agent/request-error', async (e, next) => {
    if (e.failure?.code !== 'LOCALLM_MOVED') return next()
    const step = prepared.get(e.agent)
    const now = moved.get(e.agent?.id)
    moved.delete(e.agent?.id)
    if (!step || !now) return undefined
    const from = lead(e.agent)
    for (const end = Date.now() + MOVED_WAIT; !e.signal?.aborted && Date.now() < end;) {
      const has = from.model.current()
      if (has?.provider === now.provider && has?.model === now.model) {
        if (from !== e.agent) e.agent.model.select(has)
        delete step.reasoningEffort
        Object.assign(step, has)
        return { kind: 'retry' }
      }
      await new Promise((r) => setTimeout(r, 50))
    }
    return undefined
  }, { prepend: true })
  // dsh asks for a summary with the conversation's own words, but leaves out its Think level: it then
  // goes out at the provider's usual one. The level is written at the start of the prompt (Qwen4's,
  // Glimmer's), and Claude's cache goes by it too, so at any other level the whole conversation was
  // read again. It's asked for at the level the last step had.
  const sameLevel = (options, session) => {
    try {
      const last = session?.requestHeader()?.config
      if (last?.reasoningEffort && options.reasoningEffort === undefined && last.provider === options.provider && last.model === options.model) {
        options.reasoningEffort = last.reasoningEffort
      }
    } catch {}
  }
  // Glimmer says only "500" when a picture doesn't fit on the graphics card, and dsh would try it again
  // and again. LocalLM finds the reason in the model's log.
  const inWords = async (part, log, options) => {
    const failure = part?.type === 'finish' && part.reason?.kind === 'error' ? part.reason.failure : undefined
    if (!failure || !(failure.status === 500 || /^500\b/.test(String(failure.message)))) return part
    let answer = null
    try {
      answer = await ask({ type: 'failed', provider: options.provider, model: options.model, log }, options.signal)
    } catch {}
    if (typeof answer?.why !== 'string') return part
    return { ...part, reason: { kind: 'error', failure: { message: answer.why, code: 'LOCALLM_REFUSED' } } }
  }
  ctx.on('llm/stream', (options, next) => (async function* () {
    let answer
    try {
      let session
      try { session = ctx.get('sessions')?.get(options.sessionId) } catch {}
      if (options.purpose === 'compaction') sameLevel(options, session)
      answer = await ask({
        type: 'model',
        provider: options.provider,
        model: options.model,
        purpose: options.purpose,
        sessionId: options.sessionId,
        parentSession: session?.header?.parentSession,
        origin: session?.header?.origin,
      }, options.signal)
    } catch {
      answer = null
    }
    if (answer?.allow === true) {
      const id = requestKey(options)
      if (answer.key) keys.set(id, answer.key)
      try {
        if (answer.log === undefined) yield* next()
        else for await (const part of next()) yield await inWords(part, answer.log, options)
      } finally {
        if (answer.key && keys.get(id) === answer.key) keys.delete(id)
      }
      return
    }
    const failure = answer?.cancelled
      ? { message: 'the turn was stopped', code: 'ABORTED' }
      : { message: String(answer?.reason || NO_MODEL), code: answer?.now ? 'LOCALLM_MOVED' : 'LOCALLM_REFUSED' }
    if (answer?.now) moved.set(options.sessionId, answer.now)
    yield { type: 'finish', reason: { kind: answer?.cancelled ? 'aborted' : 'error', failure } }
  })(), { global: true, prepend: true })

  // Web search: the words go to LocalLM, which asks the search service, so no key of the user's is
  // here. dsh asks for each query of one call apart but at the same moment, with one signal: they go
  // together, so LocalLM can space them out and one that fails doesn't take the others' results along.
  // Always `available`, with no `ready`: what the model is offered never changes with the key.
  const groups = new Map() // signal -> { queries, answer }
  const search = async (request, signal) => {
    const by = signal ?? {}
    let group = groups.get(by)
    if (!group) {
      const queries = []
      const answer = new Promise((r) => setTimeout(r, 5)).then(() => {
        groups.delete(by)
        return ask({ type: 'search', queries, max: request.maxResults }, signal)
      })
      group = { queries, answer }
      groups.set(by, group)
    }
    const i = group.queries.push(String(request.query)) - 1
    const answer = await group.answer
    const mine = answer?.answers?.[i]
    if (Array.isArray(mine?.sources)) return { sources: mine.sources, truncated: false }
    const why = answer?.cancelled ? 'the search was stopped' : String(mine?.error || answer?.error || NO_SEARCH)
    // (the failure is told once, beside what the others found)
    if (answer?.answers?.some((a) => a?.sources?.length)) {
      return { sources: [], truncated: false, ...(answer.answers.findIndex((a) => a?.error) === i ? { content: why } : {}) }
    }
    const e = new Error(why)
    e.name = 'WebError'
    e.code = answer?.cancelled ? 'WEB_ABORTED' : 'WEB_PROVIDER_ERROR'
    throw e
  }

  // Web pages: dsh's own fetcher gets them, with its checks and limits, but isn't let cut the HTML at
  // 100,000 characters, which left only the menus of many pages. LocalLM then leaves out what isn't
  // content and gives a long page in parts (src/dsh/page.rs), and dsh makes Markdown of it under its
  // notice, as ever. Without an answer it's the page as dsh gives it. A page LocalLM leaves alone too.
  const PAGE_CHARS = 3e6
  const PART = /#(?:whole-page-)?part-\d+$/
  const KEPT = 5 * 60 * 1000
  const pages = [] // the last few long ones, for their next parts: { url, result, at }
  const fetchPage = async (web, request, signal) => {
    const http = web.fetchProviders.get('http')
    if (!http) {
      const e = new Error('dsh has no fetcher for web pages')
      e.name = 'WebError'
      e.code = 'WEB_PROVIDER_UNAVAILABLE'
      throw e
    }
    const own = http.limits?.maxBodyChars
    if (!(own > 0)) return http.fetch(request, signal)
    const asked = String(request.url)
    const url = asked.split('#')[0]
    let result = PART.test(asked) ? pages.find((p) => p.url === url && Date.now() - p.at < KEPT)?.result : undefined
    if (!result) {
      const wide = Object.create(http, { limits: { value: { ...http.limits, maxBodyChars: Math.max(own, PAGE_CHARS) } } })
      result = await wide.fetch(request, signal)
    }
    const { kind, content } = result.body
    let answer = null
    try {
      answer = await ask({ type: 'page', url: asked, html: kind === 'html', content, cut: result.truncated === true }, signal)
    } catch {}
    if (typeof answer?.content === 'string') {
      if (answer.parts > 1 && !pages.some((p) => p.result === result)) {
        const old = pages.findIndex((p) => p.url === url)
        if (old >= 0) pages.splice(old, 1)
        pages.push({ url, result, at: Date.now() })
        if (pages.length > 3) pages.shift()
      }
      return { ...result, body: { kind, content: answer.content }, truncated: answer.cut === true }
    }
    return content.length > own ? { ...result, body: { kind, content: content.slice(0, own) }, truncated: true } : result
  }
  ctx.inject(['web'], (scope) => {
    scope.web.registerFetchProvider({
      id: String(config.search),
      title: 'LocalLM, directly',
      description: 'From this computer, with dsh\'s own fetcher. Long pages come in parts.',
      available: () => true,
      fetch: (request, signal) => fetchPage(scope.web, request, signal),
    })
    scope.web.registerSearchProvider({
      id: String(config.search),
      title: 'LocalLM web search',
      description: 'Tavily with the user\'s key, else DuckDuckGo.',
      available: () => true,
      search,
    })
  })

  // dsh's sandbox asking to go wider than the session's preset.
  ctx.on('approval/request', async (req) => {
    let answer
    try {
      answer = await ask({
        type: 'approval',
        toolName: req.toolName,
        callId: req.callId,
        reason: req.reason,
        ...sessionOf(req.agent),
      }, req.signal)
    } catch {
      answer = null
    }
    if (answer?.cancelled) return 'cancelled'
    if (answer?.tell === true) told.add(`${req.agent?.id} ${req.callId}`)
    return answer?.allow === true ? 'allowed-once' : 'rejected'
  }, { prepend: true })

  // ask_user_question and exit_plan_mode's plan review.
  ctx.on('user-questions/request', async (req) => {
    let answer
    try {
      answer = await ask({
        type: 'question',
        questions: req.questions,
        // a plan review names its exit_plan_mode call in its intent
        callId: req.wait?.callId ?? req.questions?.find((q) => q?.intent?.callId)?.intent?.callId ?? askerOf(req),
        ...sessionOf(req.agent),
      }, req.signal)
    } catch {
      answer = null
    }
    if (answer && !answer.cancelled && Array.isArray(answer.answers)) return { answers: answer.answers }
    const e = new Error(answer?.cancelled ? 'the turn was stopped' : (answer?.dismissed ? 'the user cancelled ask_user_question' : NO_ANSWER))
    e.name = 'UserQuestionError'
    e.code = 'ASK_CANCELLED'
    throw e
  }, { prepend: true })
}
