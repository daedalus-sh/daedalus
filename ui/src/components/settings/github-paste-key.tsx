import { useId, useState } from 'react'
import { pasteAppKeyFn } from '../../server/settings'
import { Button } from '../ui/button'
import { Textarea } from '../ui/textarea'
import { useAction } from '../use-action'
import { Out, TextField } from './parts'
import { ERROR_NOTE } from './shared'
import { AskDialog, DialogFoot } from './side-panel'

/**
 * A new private key for the App this home already has. The one place where three secrets are typed at
 * once, so it has a file of its own: they are sent once, cleared on the way out, and nothing comes back.
 */
export function PasteKey({ settingsUrl }: { settingsUrl: string | undefined }) {
  const pemId = useId()
  const [open, setOpen] = useState(false)
  const [pem, setPem] = useState('')
  const [webhookSecret, setWebhookSecret] = useState('')
  const [clientSecret, setClientSecret] = useState('')
  const { run, busy, error, notice, clear } = useAction()
  const forget = () => {
    setPem('')
    setWebhookSecret('')
    setClientSecret('')
  }
  const close = () => {
    setOpen(false)
    forget()
    clear()
  }
  const ready = !busy && pem.trim() !== '' && webhookSecret !== '' && clientSecret !== ''
  return (
    <>
      <Button variant="outline" onClick={() => setOpen(true)}>
        Paste a new key
      </Button>
      {open && (
        <AskDialog
          title={notice === null ? 'New GitHub key' : 'Taken in'}
          detail={
            notice ?? (
              <>
                For a key that was lost or changed. All three are kept in one sealed file, so they
                are replaced together. Make them on{' '}
                {settingsUrl === undefined ? (
                  'the settings page of the App'
                ) : (
                  <Out href={settingsUrl}>the settings page of the App</Out>
                )}
                , and save the same webhook secret there.
              </>
            )
          }
          onClose={close}
        >
          {notice !== null ? (
            <DialogFoot>
              <Button onClick={close}>Done</Button>
            </DialogFoot>
          ) : (
            <form
              className="flex flex-col gap-4"
              onSubmit={(e) => {
                e.preventDefault()
                if (!ready) return
                const data = { pem, webhookSecret, clientSecret }
                forget()
                run(() => pasteAppKeyFn({ data }), {
                  notice:
                    'It is sealed and being applied. Until GitHub has the same webhook secret, no build starts by itself.',
                })
              }}
            >
              <div className="flex flex-col gap-1.5">
                <label htmlFor={pemId} className="text-ui font-semibold">
                  Private key
                </label>
                <Textarea
                  id={pemId}
                  rows={5}
                  value={pem}
                  spellCheck={false}
                  autoComplete="off"
                  placeholder="-----BEGIN RSA PRIVATE KEY-----"
                  onChange={(e) => setPem(e.target.value)}
                  className="max-h-60 font-mono text-note md:text-note"
                />
              </div>
              <TextField
                label="Webhook secret"
                type="password"
                autoComplete="off"
                value={webhookSecret}
                onValue={setWebhookSecret}
              />
              <TextField
                label="Client secret"
                type="password"
                autoComplete="off"
                value={clientSecret}
                onValue={setClientSecret}
              />
              {error !== null && (
                <p role="alert" className={ERROR_NOTE}>
                  {error}
                </p>
              )}
              <DialogFoot>
                <Button type="button" variant="ghost" onClick={close}>
                  Cancel
                </Button>
                <Button type="submit" disabled={!ready}>
                  {busy ? 'Sealing it' : 'Seal and apply'}
                </Button>
              </DialogFoot>
            </form>
          )}
        </AskDialog>
      )}
    </>
  )
}
