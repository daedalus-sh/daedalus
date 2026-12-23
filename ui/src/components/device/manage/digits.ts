/** "418206" as it is read aloud: 418 206. */
export const spaced = (code: string): string => code.replace(/^(\d{3})(\d{3})$/, '$1 $2')
