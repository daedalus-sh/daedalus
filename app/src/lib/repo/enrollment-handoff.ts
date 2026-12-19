import { randomUUID } from 'node:crypto'
import { sql } from '../../host/db'
import { enrollmentGeneration, enrollmentOwner, type Legacy } from '../../host/legacy-enrollment'

// Admission commits before the first side effect. A missing reply or a
// process crash leaves evidence for inspection. No deadline reopens a gate.
export const legacy: Legacy = async (operation, paused, work) => {
  if (enrollmentOwner() !== 'legacy') return paused
  const id = randomUUID()
  const rows = await sql`
    INSERT INTO enrollment_handoff.operations(id,operation)
    SELECT ${id}::uuid,${operation} FROM enrollment_handoff.gate
    WHERE singleton AND generation=${enrollmentGeneration()} AND phase='legacy' FOR SHARE
    RETURNING id`
  if (rows.length !== 1) return paused
  const result = await work()
  const gone =
    await sql`DELETE FROM enrollment_handoff.operations WHERE id=${id}::uuid RETURNING id`
  if (gone.length !== 1) throw new Error('Enrollment operation needs inspection')
  return result
}
