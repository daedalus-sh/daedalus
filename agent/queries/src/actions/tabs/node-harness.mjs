import {registerHooks} from 'node:module'
import {readFileSync} from 'node:fs'
registerHooks({resolve(s,ctx,next){
  for (const n of ['collect','github','parse']) if (s==='./'+n) return next('./'+n+'.ts',ctx)
  if (s.endsWith('/contract/decode')) return next('./decode.ts',ctx)
  return next(s,ctx)
}})
const [,, fixture, filesFixture, nowIso] = process.argv
const now = Date.parse(nowIso)
Date.now = () => now
const c = JSON.parse(readFileSync(fixture))
const doc = JSON.parse(readFileSync(filesFixture))
const {scanWorkflow} = await import('./parse.ts')
globalThis.__repos = c.repos.map(r => {
  const runs = r.runs?.workflow_runs ?? []
  const jobs = new Map()
  for (const j of r.jobs ?? []) {
    const run = runs.find(x => x.id === j.run)
    if (run && run.attempt === j.attempt) jobs.set(j.run, j.page.jobs)
  }
  const repo = { fullName: r.fullName, short: r.fullName.split('/')[1] ?? r.fullName, kind: r.kind, url: 'https://github.com/' + r.fullName }
  // `readWorkflows`, its directory and files from the published document.
  const dir = doc.repos.find(d => d.fullName.toLowerCase() === r.fullName.toLowerCase())
  const files = new Map((dir?.files ?? []).map(f => [f.path, scanWorkflow(f.text)]))
  const fromApi = r.workflows?.workflows ?? []
  const workflows = fromApi.length > 0
    ? fromApi.map(w => ({ id: String(w.id), name: w.name, path: w.path, state: w.state, url: w.url, file: files.get(w.path) ?? null }))
    : [...files.entries()].map(([path, file]) => ({
        id: path, name: file.name ?? path.replace(/^\.github\/workflows\//, ''), path, state: 'unknown',
        url: `${repo.url}/blob/HEAD/${path}`, file,
      }))
  return {
    repo,
    access: { runs: r.access.runs, workflows: r.access.workflows, files: dir.access },
    runs, runsTotal: r.runs?.total_count ?? 0, jobs, workflows,
  }
})
const {loadRuns} = await import('./runs.ts')
const {loadWorkflows} = await import('./workflows.ts')
const {loadMinutes} = await import('./minutes.ts')
const {cronWords} = await import('./parse.ts')
const runs = await loadRuns({}); delete runs.budget
const wf = await loadWorkflows({})
// The scanner and cron words alone, file by file and cron by cron.
const scans = doc.repos.flatMap(d => d.files.map(f => ({path: d.fullName + ':' + f.path, file: scanWorkflow(f.text)})))
const crons = ['0 3 * * *', '*/15 * * * *', '30 4 * * 1', '30 4 * * 7', '0 */6 * * *', '5 7 1 * *', '', '  ', '5', '7 8', '1 2 * * * extra', ' 0  9 * * * ', '0 */2 1 * *', '*/5 */2 * * *', 'x y * *']
  .map(c => [c, cronWords(c)])
console.log(JSON.stringify({runs, workflows: wf, minutes: await loadMinutes({}), scans, crons}, null, 1))
