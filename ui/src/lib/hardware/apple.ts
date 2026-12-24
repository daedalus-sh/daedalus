import type { Part, Photo } from './catalog'

// What Apple calls each of its machines, by the identifier the machine gives of itself: the Macs as
// Apple's own list of models names them. One that is not here keeps its identifier.

const NAMES: Record<string, string> = {
  'MacBookAir10,1': 'MacBook Air (M1, 2020)',
  'Mac14,2': 'MacBook Air (M2, 2022)',
  'Mac14,15': 'MacBook Air (15-inch, M2, 2023)',
  'Mac15,12': 'MacBook Air (13-inch, M3, 2024)',
  'Mac15,13': 'MacBook Air (15-inch, M3, 2024)',
  'Mac16,12': 'MacBook Air (13-inch, M4, 2025)',
  'Mac16,13': 'MacBook Air (15-inch, M4, 2025)',
  'Mac17,3': 'MacBook Air (13-inch, M5)',
  'Mac17,4': 'MacBook Air (15-inch, M5)',
  'MacBookPro17,1': 'MacBook Pro (13-inch, M1, 2020)',
  'MacBookPro18,1': 'MacBook Pro (16-inch, 2021)',
  'MacBookPro18,2': 'MacBook Pro (16-inch, 2021)',
  'MacBookPro18,3': 'MacBook Pro (14-inch, 2021)',
  'MacBookPro18,4': 'MacBook Pro (14-inch, 2021)',
  'Mac14,7': 'MacBook Pro (13-inch, M2, 2022)',
  'Mac14,5': 'MacBook Pro (14-inch, 2023)',
  'Mac14,9': 'MacBook Pro (14-inch, 2023)',
  'Mac14,6': 'MacBook Pro (16-inch, 2023)',
  'Mac14,10': 'MacBook Pro (16-inch, 2023)',
  'Mac15,3': 'MacBook Pro (14-inch, Nov 2023)',
  'Mac15,6': 'MacBook Pro (14-inch, Nov 2023)',
  'Mac15,8': 'MacBook Pro (14-inch, Nov 2023)',
  'Mac15,10': 'MacBook Pro (14-inch, Nov 2023)',
  'Mac15,7': 'MacBook Pro (16-inch, Nov 2023)',
  'Mac15,9': 'MacBook Pro (16-inch, Nov 2023)',
  'Mac15,11': 'MacBook Pro (16-inch, Nov 2023)',
  'Mac16,1': 'MacBook Pro (14-inch, 2024)',
  'Mac16,6': 'MacBook Pro (14-inch, 2024)',
  'Mac16,8': 'MacBook Pro (14-inch, 2024)',
  'Mac16,5': 'MacBook Pro (16-inch, 2024)',
  'Mac16,7': 'MacBook Pro (16-inch, 2024)',
  'Mac17,2': 'MacBook Pro (14-inch, M5)',
  'Mac17,7': 'MacBook Pro (14-inch, M5 Pro or M5 Max)',
  'Mac17,9': 'MacBook Pro (14-inch, M5 Pro or M5 Max)',
  'Mac17,6': 'MacBook Pro (16-inch, M5 Pro or M5 Max)',
  'Mac17,8': 'MacBook Pro (16-inch, M5 Pro or M5 Max)',
  'Mac17,11': 'MacBook Pro (14-inch PROLED XDR, M5 Pro or M5 Max)',
  'Mac17,13': 'MacBook Pro (14-inch PROLED XDR, M5 Pro or M5 Max)',
  'Mac17,10': 'MacBook Pro (16-inch PROLED XDR, M5 Pro or M5 Max)',
  'Mac17,12': 'MacBook Pro (16-inch PROLED XDR, M5 Pro or M5 Max)',
  'Mac18,1': 'MacBook Pro (14-inch, M6)',
  'iMac21,1': 'iMac (24-inch, M1, 2021)',
  'iMac21,2': 'iMac (24-inch, M1, 2021)',
  'Mac15,4': 'iMac (24-inch, 2023)',
  'Mac15,5': 'iMac (24-inch, 2023)',
  'Mac16,2': 'iMac (24-inch, 2024)',
  'Mac16,3': 'iMac (24-inch, 2024)',
  'Mac18,3': 'iMac (24-inch, M6)',
  'Mac18,4': 'iMac (24-inch, M6)',
  'Macmini9,1': 'Mac mini (M1, 2020)',
  'Mac14,3': 'Mac mini (2023)',
  'Mac14,12': 'Mac mini (2023)',
  'Mac16,10': 'Mac mini (2024)',
  'Mac16,11': 'Mac mini (2024)',
  'Mac17,16': 'Mac mini (M5 Pro)',
  'Mac18,5': 'Mac mini (M6)',
  'Mac13,1': 'Mac Studio (2022)',
  'Mac13,2': 'Mac Studio (2022)',
  'Mac14,13': 'Mac Studio (2023)',
  'Mac14,14': 'Mac Studio (2023)',
  'Mac15,14': 'Mac Studio (2025)',
  'Mac16,9': 'Mac Studio (2025)',
  'Mac17,14': 'Mac Studio (M5 Max)',
  'Mac17,15': 'Mac Studio (M5 Ultra)',
  'Mac14,8': 'Mac Pro (2023)',
  'iPhone13,1': 'iPhone 12 mini',
  'iPhone13,2': 'iPhone 12',
  'iPhone13,3': 'iPhone 12 Pro',
  'iPhone13,4': 'iPhone 12 Pro Max',
  'iPhone14,2': 'iPhone 13 Pro',
  'iPhone14,3': 'iPhone 13 Pro Max',
  'iPhone14,4': 'iPhone 13 mini',
  'iPhone14,5': 'iPhone 13',
  'iPhone14,6': 'iPhone SE (3rd generation)',
  'iPhone14,7': 'iPhone 14',
  'iPhone14,8': 'iPhone 14 Plus',
  'iPhone15,2': 'iPhone 14 Pro',
  'iPhone15,3': 'iPhone 14 Pro Max',
  'iPhone15,4': 'iPhone 15',
  'iPhone15,5': 'iPhone 15 Plus',
  'iPhone16,1': 'iPhone 15 Pro',
  'iPhone16,2': 'iPhone 15 Pro Max',
  'iPhone17,1': 'iPhone 16 Pro',
  'iPhone17,2': 'iPhone 16 Pro Max',
  'iPhone17,3': 'iPhone 16',
  'iPhone17,4': 'iPhone 16 Plus',
  'iPhone17,5': 'iPhone 16e',
  'iPhone18,1': 'iPhone 17 Pro',
  'iPhone18,2': 'iPhone 17 Pro Max',
  'iPhone18,3': 'iPhone 17',
  'iPhone18,4': 'iPhone Air',
  'iPhone18,5': 'iPhone 17e',
  'iPad13,16': 'iPad Air (5th generation)',
  'iPad13,17': 'iPad Air (5th generation)',
  'iPad13,18': 'iPad (10th generation)',
  'iPad13,19': 'iPad (10th generation)',
  'iPad14,1': 'iPad mini (6th generation)',
  'iPad14,2': 'iPad mini (6th generation)',
  'iPad14,3': 'iPad Pro 11-inch (4th generation)',
  'iPad14,4': 'iPad Pro 11-inch (4th generation)',
  'iPad14,5': 'iPad Pro 12.9-inch (6th generation)',
  'iPad14,6': 'iPad Pro 12.9-inch (6th generation)',
  'iPad14,8': 'iPad Air 11-inch (M2)',
  'iPad14,9': 'iPad Air 11-inch (M2)',
  'iPad14,10': 'iPad Air 13-inch (M2)',
  'iPad14,11': 'iPad Air 13-inch (M2)',
  'iPad15,3': 'iPad Air 11-inch (M3)',
  'iPad15,4': 'iPad Air 11-inch (M3)',
  'iPad15,5': 'iPad Air 13-inch (M3)',
  'iPad15,6': 'iPad Air 13-inch (M3)',
  'iPad15,7': 'iPad (A16)',
  'iPad15,8': 'iPad (A16)',
  'iPad16,1': 'iPad mini (A17 Pro)',
  'iPad16,2': 'iPad mini (A17 Pro)',
  'iPad16,3': 'iPad Pro 11-inch (M4)',
  'iPad16,4': 'iPad Pro 11-inch (M4)',
  'iPad16,5': 'iPad Pro 13-inch (M4)',
  'iPad16,6': 'iPad Pro 13-inch (M4)',
  'iPad16,8': 'iPad Air 11-inch (M4)',
  'iPad16,9': 'iPad Air 11-inch (M4)',
  'iPad16,10': 'iPad Air 13-inch (M4)',
  'iPad16,11': 'iPad Air 13-inch (M4)',
  'Watch6,18': 'Apple Watch Ultra',
  'Watch7,5': 'Apple Watch Ultra 2',
  'Watch7,12': 'Apple Watch Ultra 3',
  ...ofWatches('Apple Watch Series 8', 6, [14, 15, 16, 17]),
  ...ofWatches('Apple Watch Series 9', 7, [1, 2, 3, 4]),
  ...ofWatches('Apple Watch Series 10', 7, [8, 9, 10, 11]),
  ...ofWatches('Apple Watch SE 3', 7, [13, 14, 15, 16]),
  ...ofWatches('Apple Watch Series 11', 7, [17, 18, 19, 20]),
}

/** One watch is four identifiers: two sizes, with and without a mobile connection. */
function ofWatches(name: string, family: number, of: number[]): Record<string, string> {
  return Object.fromEntries(of.map((n) => [`Watch${String(family)},${String(n)}`, name]))
}

export const appleModel = (id: string): string => NAMES[id] ?? id

/** The MacBook Pros that also come in black. */
const BLACK = new Set(
  [
    ...[6, 7, 8, 9, 10, 11].map((n) => `15,${String(n)}`),
    ...[1, 5, 6, 7, 8].map((n) => `16,${String(n)}`),
    ...[2, 6, 7, 8, 9].map((n) => `17,${String(n)}`),
  ].map((n) => `Mac${n}`),
)

const seen = (what: string, width: number, height: number): Photo => ({
  src: `/device-${what}.svg`,
  width,
  height,
})

/** What each looks like from the front. Most of them look the same, so a dozen drawings are all of them. */
const LOOKS: readonly [RegExp, Photo][] = [
  [/iPhone SE/, seen('iphone-home', 316, 648)],
  [/iPhone (12|13|14$|14 Plus|16e|17e)/, seen('iphone-notch', 316, 658)],
  [/iPhone/, seen('iphone', 316, 658)],
  [/iPad/, seen('ipad', 584, 820)],
  [/Watch Ultra/, seen('watch-ultra', 526, 578)],
  [/Watch/, seen('watch', 474, 524)],
  [/MacBook/, seen('macbook', 910, 548)],
  [/iMac/, seen('imac', 547, 461)],
  [/Mac mini \((M1, 2020|2023)\)/, seen('mac-mini-wide', 788, 152)],
  [/Mac mini/, seen('mac-mini', 508, 204)],
  [/Mac Studio/, seen('mac-studio', 788, 392)],
]
export const looksLike = (name: string): Photo | null =>
  LOOKS.find(([of]) => of.test(name))?.[1] ?? null

const COLOURS = [
  { finish: { id: 'space-black', name: 'Space Black' }, photo: seen('macbook-black', 910, 548) },
  { finish: { id: 'silver', name: 'Silver' }, photo: seen('macbook', 910, 548) },
]

/** Each of them as a part: a whole machine, one for each colour it is told apart by. */
export const APPLE: readonly Part[] = Object.entries(NAMES).flatMap(([model, name]): Part[] => {
  const id = model.toLowerCase().replace(',', '-')
  const part = { kind: 'machine' as const, name, detail: '', specs: [], match: [model] }
  return BLACK.has(model)
    ? COLOURS.map((c) => ({ ...part, ...c, id: `${id}-${c.finish.id}` }))
    : [{ ...part, id, photo: looksLike(name) }]
})
