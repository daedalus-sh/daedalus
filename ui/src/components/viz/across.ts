/**
 * The columns of a row of `n` figures, so that a row that folds stays whole: six are three and three,
 * never five and one. `page` follows the page's own width, `board` the section it stands in.
 */
const PAGE: Record<number, string> = {
  1: 'grid-cols-1',
  2: 'grid-cols-2',
  3: 'grid-cols-3 @max-[30rem]/page:grid-cols-2',
  4: 'grid-cols-4 @max-[44rem]/page:grid-cols-2',
  5: 'grid-cols-5 @max-[52rem]/page:grid-cols-3 @max-[30rem]/page:grid-cols-2',
  6: 'grid-cols-3 @min-[70rem]/page:grid-cols-6 @max-[30rem]/page:grid-cols-2',
}
const BOARD: Record<number, string> = {
  1: 'grid-cols-1',
  2: 'grid-cols-2',
  3: 'grid-cols-3 @max-[26rem]/board:grid-cols-2',
  4: 'grid-cols-4 @max-[40rem]/board:grid-cols-2',
  5: 'grid-cols-5 @max-[48rem]/board:grid-cols-3 @max-[26rem]/board:grid-cols-2',
  6: 'grid-cols-3 @min-[70rem]/board:grid-cols-6 @max-[26rem]/board:grid-cols-2',
}

export const across = (n: number, of: 'page' | 'board'): string => {
  const cols = of === 'page' ? PAGE : BOARD
  // More than six stand in fours, or in threes when that is what fills the last row.
  return cols[n] ?? cols[n % 4 !== 0 && n % 3 === 0 ? 6 : 4] ?? ''
}
