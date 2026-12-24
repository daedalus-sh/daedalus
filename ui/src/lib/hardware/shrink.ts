// A photo as the server keeps one: drawn again in this browser, so it is small and says nothing of
// where or with what it was taken.

/** The longer side, and what it weighs at most. The server refuses over 2048 and 1 MB. */
const SIDE = 1200
const MOST = 700_000

/** The size it is drawn at: whole, and never larger than it was. */
export function fitted(width: number, height: number, side = SIDE): { w: number; h: number } {
  const by = Math.min(1, side / Math.max(width, height, 1))
  return { w: Math.max(1, Math.round(width * by)), h: Math.max(1, Math.round(height * by)) }
}

const blob = (c: HTMLCanvasElement, type: string) =>
  new Promise<Blob | null>((done) => c.toBlob(done, type, 0.86))

function clear(c: CanvasRenderingContext2D, w: number, h: number): boolean {
  const { data } = c.getImageData(0, 0, w, h)
  for (let i = 3; i < data.length; i += 4) if ((data[i] ?? 255) < 250) return true
  return false
}

async function base64(b: Blob): Promise<string> {
  const bytes = new Uint8Array(await b.arrayBuffer())
  let binary = ''
  // In slices: a whole photo in one call overflows the stack.
  for (let i = 0; i < bytes.length; i += 0x8000)
    binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000))
  return btoa(binary)
}

export async function shrink(file: File): Promise<string> {
  const img = await createImageBitmap(file).catch(() => {
    throw new Error('That file is not a picture this browser can read.')
  })
  try {
    for (let side = SIDE; side >= 300; side = Math.round(side * 0.7)) {
      const { w, h } = fitted(img.width, img.height, side)
      const canvas = document.createElement('canvas')
      canvas.width = w
      canvas.height = h
      const c = canvas.getContext('2d')
      if (c === null) break
      c.drawImage(img, 0, 0, w, h)
      // Safari writes no WebP and answers with a PNG; without holes in it a JPEG is far smaller.
      const webp = await blob(canvas, 'image/webp')
      const out =
        webp?.type === 'image/webp'
          ? webp
          : await blob(canvas, clear(c, w, h) ? 'image/png' : 'image/jpeg')
      if (out !== null && out.size <= MOST) return await base64(out)
    }
    throw new Error('That picture could not be made small enough.')
  } finally {
    img.close()
  }
}
