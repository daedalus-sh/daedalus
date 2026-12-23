import type { NavigateOptions } from '@tanstack/react-router'
import type { LucideIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import { Face, Row } from '../home/rows'

/** A line that is not read yet, or could not be, says so instead of a wrong thing. */
export const reading = (failed: boolean) => <span className="text-faint">{unread(failed)}</span>
export const unread = (failed: boolean) => (failed ? 'Could not be read now' : 'Reading…')

export function Line({
  to,
  icon,
  name,
  what,
  value,
}: {
  to: NavigateOptions
  icon: LucideIcon
  name: string
  what: ReactNode
  value?: ReactNode
}) {
  return <Row tight to={to} face={<Face icon={icon} />} name={name} what={what} value={value} />
}
