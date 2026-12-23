// Visual primitives for the module pages.
//
// All hand-rolled SVG and CSS, no charting library: a chart dependency would
// be the largest thing in node_modules by an order of magnitude.
//
// Absent data renders as absent, never as zero. Nothing moves but a dot of something that is working.

export type { Tone } from '../../lib/tone'
export * from './board'
export * from './charts'
export * from './columns'
export * from './stats'
