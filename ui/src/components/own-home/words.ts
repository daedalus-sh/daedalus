/** "285 MB", "1.5 GB", from MB. */
export const sizeOf = (mb: number): string =>
  mb < 1000 ? `${String(mb)} MB` : `${String(Math.round((mb / 1024) * 10) / 10)} GB`
