import {registerHooks} from 'node:module'
import {readFileSync} from 'node:fs'
registerHooks({resolve(s,ctx,next){
  for (const n of ['collect','github','parse']) if (s==='./'+n) return next('./'+n+'.ts',ctx)
  if (s.endsWith('/contract/decode')) return next('./decode.ts',ctx)
  return next(s,ctx)
}})
const [,, fixture, nowIso] = process.argv
const now = Date.parse(nowIso)
Date.now = () => now
const c = JSON.parse(readFileSync(fixture))
globalThis.__repos = c.repos.map(r => {
  const runs = r.runs?.workflow_runs ?? []
  const jobs = new Map()
  for (const j of r.jobs ?? []) {
    const run = runs.find(x => x.id === j.run)
    if (run && run.attempt === j.attempt) jobs.set(j.run, j.page.jobs)
  }
  return {
    repo: { fullName: r.fullName, short: r.fullName.split('/')[1] ?? r.fullName, kind: r.kind, url: 'https://github.com/' + r.fullName },
    access: { runs: r.access.runs, workflows: r.access.workflows, files: 'app' },
    runs, runsTotal: r.runs?.total_count ?? 0, jobs,
    workflows: (r.workflows?.workflows ?? []).map(w => ({ id: String(w.id), name: w.name, path: w.path, state: w.state, url: w.url, file: null })),
  }
})
const {loadRuns} = await import('./runs.ts')
const {loadWorkflows} = await import('./workflows.ts')
const {loadMinutes} = await import('./minutes.ts')
const runs = await loadRuns({}); delete runs.budget
const wf = await loadWorkflows({}); for (const r of wf.repos) delete r.access
console.log(JSON.stringify({runs, workflows: wf, minutes: await loadMinutes({})}, null, 1))
