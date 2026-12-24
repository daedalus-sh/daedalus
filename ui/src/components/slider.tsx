// A setting's two controls that carry a label of their own: a capped slider and a switch row.

import { type ReactNode, useEffect, useId, useRef, useState } from 'react'
import { cn } from '../lib/cn'
import { Switch } from './ui/switch'

/**
 * A resource ceiling. The lowest position is "no limit", not zero: `onChange` emits null there.
 */
export function Slider({
  label,
  hint,
  value,
  min,
  max,
  step,
  format,
  disabled,
  onChange,
}: {
  label: string
  hint?: string
  value: number | null
  min: number
  max: number
  step: number
  format: (v: number) => ReactNode
  disabled?: boolean
  onChange: (v: number | null) => void
}) {
  // Below `min`, so "no limit" is a place the thumb can reach.
  const OFF = min - step
  // The thumb follows the hand; what it is let go at is the choice, once.
  const input = useRef<HTMLInputElement>(null)
  const [held, hold] = useState<number | null | undefined>(undefined)
  const latest = useRef({ value, onChange })
  latest.current = { value, onChange }
  useEffect(() => {
    const el = input.current
    if (el === null) return
    const letGo = () => {
      const v = Number(el.value) <= OFF ? null : Number(el.value)
      hold(undefined)
      if (v !== latest.current.value) latest.current.onChange(v)
    }
    el.addEventListener('change', letGo)
    return () => el.removeEventListener('change', letGo)
  }, [OFF])
  const shown = held === undefined ? value : held
  return (
    <div
      className={cn(
        'grid min-h-14 grid-cols-[minmax(0,1fr)_auto] items-center gap-x-6 gap-y-2 border-border border-b py-2.5 last-of-type:border-b-0',
        '@min-[34rem]/board:grid-cols-[minmax(13rem,1fr)_minmax(10rem,1.5fr)_6.5rem]',
        disabled === true && 'opacity-50',
      )}
    >
      <div className="min-w-0 text-body font-semibold">
        {label}
        {hint !== undefined && (
          <small className="block text-balance text-ui font-normal text-muted-foreground">
            {hint}
          </small>
        )}
      </div>
      <input
        ref={input}
        type="range"
        className={cn(
          'col-span-full w-full cursor-pointer appearance-none bg-transparent disabled:cursor-not-allowed max-rail:h-11',
          '@min-[34rem]/board:col-auto',
          // Each engine drops the other's rules, so both are spelled.
          '[&::-webkit-slider-runnable-track]:h-1 [&::-webkit-slider-runnable-track]:rounded-full [&::-webkit-slider-runnable-track]:bg-press',
          '[&::-moz-range-track]:h-1 [&::-moz-range-track]:rounded-full [&::-moz-range-track]:bg-press',
          '[&::-webkit-slider-thumb]:-mt-1.5 [&::-webkit-slider-thumb]:size-4 [&::-webkit-slider-thumb]:appearance-none [&::-webkit-slider-thumb]:rounded-full',
          '[&::-moz-range-thumb]:size-4 [&::-moz-range-thumb]:rounded-full [&::-moz-range-thumb]:border-0',
          // With no limit the thumb is a ring: nothing is set.
          shown === null
            ? '[&::-webkit-slider-thumb]:bg-card [&::-webkit-slider-thumb]:shadow-[inset_0_0_0_1.5px_var(--muted-foreground)] [&::-moz-range-thumb]:bg-card [&::-moz-range-thumb]:shadow-[inset_0_0_0_1.5px_var(--muted-foreground)]'
            : '[&::-webkit-slider-thumb]:bg-primary [&::-moz-range-thumb]:bg-primary',
        )}
        min={OFF}
        max={max}
        step={step}
        value={shown ?? OFF}
        disabled={disabled}
        aria-label={label}
        onChange={(e) => {
          const v = Number(e.target.value)
          hold(v <= OFF ? null : v)
        }}
      />
      <div className="min-w-[5.5rem] text-right text-ui whitespace-nowrap tabular-nums max-[34rem]:col-start-2 max-[34rem]:row-start-1 [&_small]:ml-1 [&_small]:text-ui [&_small]:text-muted-foreground">
        {shown === null ? <span className="text-muted-foreground">No limit</span> : format(shown)}
      </div>
    </div>
  )
}

/** A switch row: what it does left, the switch right. The whole row presses it. */
export function Toggle({
  checked,
  onChange,
  label,
  hint,
  disabled,
}: {
  checked: boolean
  onChange: (v: boolean) => void
  label: string
  hint?: string
  disabled?: boolean
}) {
  const id = useId()
  return (
    <label
      htmlFor={id}
      className={cn(
        'flex min-h-14 cursor-pointer items-center gap-5 border-border border-b py-2.5 last:border-b-0',
        disabled === true && 'cursor-not-allowed opacity-50',
      )}
    >
      <span className="min-w-0 flex-1 text-body font-semibold">
        {label}
        {hint && (
          <small className="block text-balance text-ui font-normal text-muted-foreground">
            {hint}
          </small>
        )}
      </span>
      <Switch
        id={id}
        className="disabled:opacity-100"
        aria-label={label}
        checked={checked}
        disabled={disabled}
        onCheckedChange={onChange}
      />
    </label>
  )
}
