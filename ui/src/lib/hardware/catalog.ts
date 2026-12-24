// The products the app knows, written down once: a photograph and the figures a machine never gives of
// itself. What a machine reports is recognised here by its name; what nothing in it reports (its case,
// its cooler, its power supply) a person chooses. A part that is not here they add themselves, and what
// they say or show of one that is wins (./parts.ts).

export type PartKind =
  | 'case'
  | 'cooler'
  | 'psu'
  | 'board'
  | 'cpu'
  | 'gpu'
  | 'memory'
  | 'disk'
  | 'machine'

export type Spec = { k: string; v: string }
export type Photo = { src: string; width: number; height: number }

export type Part = {
  id: string
  kind: PartKind
  name: string
  /** One sentence on what it is, or nothing. */
  detail: string
  specs: Spec[]
  photo: Photo | null
  /** How a machine names it: any of these inside what it reports, or for a whole machine exactly that. */
  match?: string[]
  /** Which colour of a machine this is: the one thing it does not say of itself. */
  finish?: { id: string; name: string }
}

export const CATALOG: readonly Part[] = [
  // ── cases ──
  {
    id: 'jonsbo-n4',
    kind: 'case',
    name: 'Jonsbo N4',
    detail: 'Steel and wood, six 3.5" bays: the shape of a NAS, not of a tower.',
    specs: [
      { k: 'Bays', v: '6 × 3.5" + 2 × 2.5"' },
      { k: 'Board', v: 'ITX / mATX' },
      { k: 'Size', v: '286 × 300 × 228 mm' },
      { k: 'Cooler clearance', v: '70 mm' },
      { k: 'PSU', v: 'SFX, up to 125 mm' },
    ],
    photo: { src: '/part-case-jonsbo-n4.webp', width: 700, height: 603 },
  },
  {
    id: 'nzxt-s340',
    kind: 'case',
    name: 'NZXT S340',
    detail:
      'A plain steel mid-tower with a window and no optical bay, from before tempered glass was the default.',
    specs: [
      { k: 'Bays', v: '3 × 3.5" + 2 × 2.5"' },
      { k: 'Board', v: 'ATX / mATX / ITX' },
      { k: 'Slots', v: '7 expansion' },
      { k: 'GPU clearance', v: '364 mm' },
      { k: 'Cooler clearance', v: '161 mm' },
    ],
    photo: { src: '/part-case-nzxt-s340.webp', width: 556, height: 700 },
  },
  // ── coolers ──
  {
    id: 'noctua-nh-l9x65',
    kind: 'cooler',
    name: 'Noctua NH-L9x65',
    detail: 'A low cooler for small cases, 65 mm tall.',
    specs: [
      { k: 'Height', v: '65 mm' },
      { k: 'Fan', v: 'NF-A9x14, 92 mm' },
      { k: 'Sockets', v: 'LGA1700 with the kit' },
    ],
    photo: { src: '/part-cooler-noctua-nh-l9x65.webp', width: 542, height: 341 },
  },
  {
    id: 'thermalright-phantom-spirit-120-se',
    kind: 'cooler',
    name: 'Thermalright Phantom Spirit 120 SE ARGB',
    detail: 'A quiet air cooler with two towers.',
    specs: [
      { k: 'Height', v: '154 mm' },
      { k: 'Fans', v: '2 × 120 mm ARGB' },
      { k: 'Heat pipes', v: '7' },
      { k: 'Socket', v: 'AM5' },
    ],
    photo: { src: '/part-cooler-thermalright-phantom-spirit-120-se.webp', width: 700, height: 700 },
  },
  // ── power supplies ──
  {
    id: 'evga-supernova-650-gm',
    kind: 'psu',
    name: 'EVGA SuperNOVA 650 GM',
    detail: 'A small, fully modular supply for small cases.',
    specs: [
      { k: 'Power', v: '650 W' },
      { k: 'Form', v: 'SFX' },
      { k: 'Rating', v: '80+ Gold' },
      { k: 'Cables', v: 'Fully modular' },
    ],
    photo: null,
  },
  {
    id: 'msi-mpg-a1000g-pcie5',
    kind: 'psu',
    name: 'MSI MPG A1000G PCIE5',
    detail: 'ATX 3.0, with a 16-pin PCIe 5 lead of its own.',
    specs: [
      { k: 'Power', v: '1000 W' },
      { k: 'Form', v: 'ATX 3.0' },
      { k: 'Rating', v: '80+ Gold' },
      { k: 'Cables', v: 'Fully modular, 12VHPWR' },
    ],
    photo: { src: '/part-psu-msi-mpg-a1000g.webp', width: 700, height: 560 },
  },
  // ── boards ──
  {
    id: 'msi-pro-b760m-p-ddr4',
    kind: 'board',
    name: 'MSI PRO B760M-P DDR4',
    detail: 'A plain mATX board that still takes DDR4. Its firmware calls it MS-7E02.',
    specs: [
      { k: 'Chipset', v: 'Intel B760' },
      { k: 'Socket', v: 'LGA1700' },
      { k: 'Memory', v: '4 × DDR4, 128 GB' },
      { k: 'M.2', v: '2' },
      { k: 'Form', v: 'mATX' },
    ],
    photo: { src: '/part-board-msi-b760m-p.webp', width: 570, height: 583 },
    match: ['B760M-P', 'MS-7E02'],
  },
  {
    id: 'gigabyte-b650-aorus-elite-ax',
    kind: 'board',
    name: 'Gigabyte B650 AORUS ELITE AX',
    detail: 'A full-size board for AM5 processors.',
    specs: [
      { k: 'Chipset', v: 'AMD B650' },
      { k: 'Socket', v: 'AM5' },
      { k: 'Memory', v: '4 × DDR5, 192 GB' },
      { k: 'M.2', v: '3, one PCIe 5' },
      { k: 'Form', v: 'ATX' },
      { k: 'Wireless', v: 'Wi-Fi 6E, Bluetooth 5.3' },
    ],
    photo: { src: '/part-board-gigabyte-b650-elite-ax.webp', width: 700, height: 525 },
    match: ['B650 AORUS ELITE AX'],
  },
  // ── processors ──
  {
    id: 'intel-i5-12600k',
    kind: 'cpu',
    name: 'Intel Core i5-12600K',
    detail: 'Six fast cores and four frugal ones, with graphics of its own.',
    specs: [
      { k: 'Cores', v: '6P + 4E, 16 threads' },
      { k: 'Boost', v: '4.9 GHz' },
      { k: 'Graphics', v: 'Intel UHD 770' },
    ],
    photo: { src: '/part-cpu-i5-12600k.webp', width: 458, height: 482 },
    match: ['i5-12600K'],
  },
  {
    id: 'amd-ryzen-7-7800x3d',
    kind: 'cpu',
    name: 'AMD Ryzen 7 7800X3D',
    detail: 'Eight cores under 96 MB of stacked cache, which is what games want.',
    specs: [
      { k: 'Cores', v: '8, 16 threads' },
      { k: 'Boost', v: '5.0 GHz' },
      { k: 'Cache', v: '96 MB L3' },
    ],
    photo: { src: '/part-cpu-ryzen-7800x3d.webp', width: 700, height: 700 },
    match: ['7800X3D'],
  },
  // ── graphics ──
  {
    id: 'amd-radeon-rx-7900-xtx',
    kind: 'gpu',
    name: 'AMD Radeon RX 7900 XTX',
    detail: 'A graphics card with 24 GB of memory of its own.',
    specs: [
      { k: 'Memory', v: '24 GB GDDR6' },
      { k: 'Compute units', v: '96' },
      { k: 'Power', v: '355 W' },
    ],
    photo: { src: '/part-gpu-rx-7900-xtx.webp', width: 700, height: 700 },
    match: ['7900 XTX', '7900XTX'],
  },
  // ── memory ──
  {
    id: 'corsair-vengeance-lpx-64',
    kind: 'memory',
    name: 'Corsair Vengeance LPX',
    detail: 'Low modules, which leave room for a large cooler.',
    specs: [
      { k: 'Kit', v: '2 × 32 GB DDR4' },
      { k: 'Speed', v: '3200 MT/s, CL16' },
    ],
    photo: { src: '/part-ram-vengeance-lpx.webp', width: 700, height: 256 },
    match: ['CMK64GX4M2E3200C16', 'Vengeance LPX'],
  },
  {
    id: 'tforce-delta-rgb-ddr5-32',
    kind: 'memory',
    name: 'T-Force Delta RGB DDR5',
    detail: 'A fast kit, 7200 MT/s.',
    specs: [
      { k: 'Kit', v: '2 × 16 GB DDR5' },
      { k: 'Speed', v: '7200 MT/s, CL34' },
    ],
    photo: { src: '/part-ram-tforce-delta-ddr5.webp', width: 700, height: 700 },
    // SMBIOS spells the kit "UD5-7200": Team's DDR5 part family, not the SKU.
    match: ['FF3D532G7200HC34ADC01', 'UD5-7200', 'T-Force', 'TEAMGROUP'],
  },
  // ── drives ──
  {
    id: 'crucial-t700-4tb',
    kind: 'disk',
    name: 'Crucial T700 4 TB',
    detail: 'A PCIe 5 drive under its own heatsink.',
    specs: [
      { k: 'Interface', v: 'PCIe 5.0 x4' },
      { k: 'Read', v: '12,400 MB/s' },
    ],
    photo: { src: '/part-disk-crucial-t700.webp', width: 642, height: 493 },
    match: ['CT4000T700SSD3', 'T700'],
  },
  {
    id: 'seagate-ironwolf-pro-16tb',
    kind: 'disk',
    name: 'Seagate IronWolf Pro, 16 TB',
    detail: 'A hard disk made to run all day beside others.',
    specs: [
      { k: 'Interface', v: 'SATA' },
      { k: 'Turns', v: '7,200 rpm' },
    ],
    photo: { src: '/disk-ironwolf-pro.webp', width: 480, height: 696 },
    match: ['ST16000NE000'],
  },
  {
    id: 'samsung-990-pro',
    kind: 'disk',
    name: 'Samsung 990 PRO',
    detail: 'A PCIe 4 drive.',
    specs: [{ k: 'Interface', v: 'PCIe 4.0 x4' }],
    photo: { src: '/disk-990-pro.webp', width: 700, height: 346 },
    match: ['Samsung SSD 990 PRO'],
  },
]
