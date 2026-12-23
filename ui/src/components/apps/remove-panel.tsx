import { useRouter } from '@tanstack/react-router'
import { useState } from 'react'
import { deleteAppFn } from '../../server/registry'
import { TypedConfirm } from '../armed-confirm'
import { Alert, AlertDescription } from '../ui/alert'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { Section } from '../viz'

/** Take an app off this server. Its name is typed, and what stays is said beside it. */
export function RemovePanel({
  name,
  postgres,
  objectStorage,
}: {
  name: string
  postgres: boolean
  objectStorage: boolean
}) {
  const router = useRouter()
  const [confirm, setConfirm] = useState('')
  const { run, busy, error } = useAction()

  const remove = () => {
    run(() => deleteAppFn({ data: { name } }), {
      invalidate: false,
      onDone: () => router.navigate({ to: '/apps' }),
    })
  }

  return (
    <Section title="Remove it">
      <div className="grid grid-cols-[minmax(0,1fr)_minmax(15rem,20rem)] items-start gap-6 max-[50rem]:grid-cols-[minmax(0,1fr)]">
        <div className="text-ui [&>p]:m-0">
          <p>It stops, and its address, variables, tasks and list of builds go when you apply.</p>
          <p className="mt-2! text-muted-foreground">
            What stays:{' '}
            {[
              postgres && 'its database',
              objectStorage && 'its files and their key',
              'its secrets',
              'its code on GitHub',
              'its built images',
            ]
              .filter((s): s is string => typeof s === 'string')
              .join(', ')}
            . An app made again with the same name finds them.
          </p>
        </div>
        <div className="flex flex-col items-stretch gap-2.5">
          <TypedConfirm
            name={name}
            value={confirm}
            onChange={setConfirm}
            className="flex-col items-stretch gap-1"
            inputClassName="w-full"
          />
          {error !== null && (
            <Alert variant="warning" className="text-foreground">
              <AlertDescription>{error}</AlertDescription>
            </Alert>
          )}
          <Button
            type="button"
            variant="destructive"
            size="sm"
            disabled={confirm !== name || busy}
            onClick={remove}
          >
            {busy ? 'Removing…' : 'Remove'}
          </Button>
        </div>
      </div>
    </Section>
  )
}
