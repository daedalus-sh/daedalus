import { readdirSync } from 'node:fs'
import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'
export default defineConfig({
  // @daedalus/ui/*, the name a module page imports the shell by (tsconfig.json).
  resolve: { tsconfigPaths: true },
  define: {
    __MARKS__: JSON.stringify(readdirSync('public').filter((f) => f.startsWith('icon-'))),
  },
  plugins: [
    tailwindcss(),
    react(),
    {
      name: 'browser-only',
      generateBundle(_, bundle) {
        for (const chunk of Object.values(bundle)) {
          if (chunk.type !== 'chunk') continue
          for (const id of Object.keys(chunk.modules)) {
            if (id.endsWith('/src/host/controller/generated/constants.ts')) continue
            if (
              /\/src\/(host|lib\/repo)\/|node:|vite-browser-external|@tanstack\/react-start\//.test(
                id,
              )
            )
              this.error('Server dependency in browser: ' + id)
          }
        }
      },
    },
  ],
})
