const NAMES: Record<string, string> = {
  windows: 'Windows',
  macos: 'macOS',
  linux: 'Linux',
  ios: 'iOS',
  ipados: 'iPadOS',
  watchos: 'watchOS',
}

export const osName = (os: string | null): string => (os === null ? '' : (NAMES[os] ?? os))
