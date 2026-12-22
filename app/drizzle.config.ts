import { defineConfig } from 'drizzle-kit'

// `drizzle-kit check` and `generate` diff src/host/schema.ts against drizzle/
// and connect to nothing, but this file is read first, so any postgres URL will
// do. Nothing applies these migrations any more: they are the record of the
// database until it is dropped (Daedalus 1.0 wave 6.10.3).
const url = process.env.DATABASE_URL
if (url === undefined) {
  throw new Error('DATABASE_URL is not set: any postgres URL will do')
}

export default defineConfig({
  schema: './src/host/schema.ts',
  out: './drizzle',
  dialect: 'postgresql',
  dbCredentials: { url },
})
