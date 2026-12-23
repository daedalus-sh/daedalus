// A zip of a few text files, stored as they are: what a report is saved as.

export type TextFile = { name: string; text: string }

const TABLE = Uint32Array.from({ length: 256 }, (_, n) => {
  let c = n
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1
  return c >>> 0
})

function crc32(bytes: Uint8Array): number {
  let c = 0xffffffff
  for (const b of bytes) c = (TABLE[(c ^ b) & 0xff] ?? 0) ^ (c >>> 8)
  return (c ^ 0xffffffff) >>> 0
}

/** The fields a file has both before its bytes and in the list at the end. */
function facts(name: Uint8Array, bytes: Uint8Array, when: Date): Uint8Array {
  const v = new DataView(new ArrayBuffer(26))
  v.setUint16(0, 20, true)
  v.setUint16(2, 0x0800, true) // names in UTF-8
  v.setUint16(
    6,
    (when.getHours() << 11) | (when.getMinutes() << 5) | (when.getSeconds() >> 1),
    true,
  )
  v.setUint16(
    8,
    ((when.getFullYear() - 1980) << 9) | ((when.getMonth() + 1) << 5) | when.getDate(),
    true,
  )
  v.setUint32(10, crc32(bytes), true)
  v.setUint32(14, bytes.length, true)
  v.setUint32(18, bytes.length, true)
  v.setUint16(22, name.length, true)
  return new Uint8Array(v.buffer)
}

export function zip(files: readonly TextFile[], when: Date): Uint8Array<ArrayBuffer> {
  const utf8 = new TextEncoder()
  const body: Uint8Array[] = []
  const list: Uint8Array[] = []
  let at = 0
  for (const f of files) {
    const name = utf8.encode(f.name)
    const bytes = utf8.encode(f.text)
    const said = facts(name, bytes, when)
    const entry = new DataView(new ArrayBuffer(20))
    entry.setUint32(16, at, true)
    list.push(
      Uint8Array.of(0x50, 0x4b, 1, 2, 20, 0),
      said,
      new Uint8Array(entry.buffer).subarray(6),
      name,
    )
    body.push(Uint8Array.of(0x50, 0x4b, 3, 4), said, name, bytes)
    at += 4 + said.length + name.length + bytes.length
  }
  const size = list.reduce((n, p) => n + p.length, 0)
  const end = new DataView(new ArrayBuffer(22))
  end.setUint32(0, 0x06054b50, true)
  end.setUint16(8, files.length, true)
  end.setUint16(10, files.length, true)
  end.setUint32(12, size, true)
  end.setUint32(16, at, true)
  const out = new Uint8Array(at + size + 22)
  let to = 0
  for (const p of [...body, ...list, new Uint8Array(end.buffer)]) {
    out.set(p, to)
    to += p.length
  }
  return out
}
