import type { NavigateOptions } from '@tanstack/react-router'
import type { LucideIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import { Face, Row } from '../home/rows'
import { Soon } from '../skeleton'

/** What is not read yet keeps its place in grey; what could not be read says so. */
export const unread = (failed: boolean) =>
  failed ? <span className="text-faint">Could not be read now</span> : <Soon />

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
