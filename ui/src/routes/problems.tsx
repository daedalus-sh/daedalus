import { createFileRoute } from '@tanstack/react-router'
import { BellOff } from 'lucide-react'
import { ProblemBox } from '../components/home/problems'
import { useVerdict } from '../components/home/reads'
import { AllLink, Face, NoRows, Row, Rows } from '../components/home/rows'
import { PlaceHead } from '../components/place-head'
import { useModules } from '../components/tab-status'
import { EMPTY } from '../components/tokens'
import { Section } from '../components/viz'
import { called } from '../lib/called'
import { ownerTo, UNREAD } from '../lib/home'
import { allPages } from '../lib/places'

// What is wrong now, what is muted on purpose, and what could not be read.

export const Route = createFileRoute('/problems')({ component: Problems })

function Problems() {
  const modules = useModules()
  const { value, failed } = useVerdict()
  const alerts = allPages(modules).find((p) => p.key === 'monitoring/alerts')
  return (
    <>
      <PlaceHead page="/problems">{value?.home.says}</PlaceHead>
      <div className="flex flex-col gap-11">
        <Section
          title="Now"
          place="home/problems#Now"
          aside={alerts !== undefined && <AllLink to={alerts.to}>What went wrong before</AllLink>}
        >
          {value === null ? (
            <NoRows failed={failed} />
          ) : value.home.concerns.length === 0 ? (
            <p className={EMPTY}>Nothing is wrong.</p>
          ) : (
            <ProblemBox verdict={value} />
          )}
        </Section>
        {value !== null && value.home.muted.length > 0 && (
          <Section
            title="Muted on purpose"
            note="They send no mail."
            place="home/problems#Muted on purpose"
          >
            <Rows label="Muted on purpose">
              {value.home.muted.map((m) => (
                <Row
                  key={m.name}
                  to={ownerTo(m.owner, modules)}
                  face={<Face owner={m.owner} icon={BellOff} />}
                  name={m.name.includes(' ') ? m.name : called(m.name)}
                  what={m.says}
                />
              ))}
            </Rows>
          </Section>
        )}
        {value !== null && value.home.unread.length > 0 && (
          <Section title="Not read now" place="home/problems#Not read">
            <p className="m-0 text-body text-muted-foreground">
              {value.home.unread.map((u) => UNREAD[u]).join(', ')}. Something may be wrong there
              that does not show here.
            </p>
          </Section>
        )}
      </div>
    </>
  )
}
