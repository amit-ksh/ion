import { createFileRoute } from '@tanstack/react-router'
import { Check } from 'lucide-react'
import { PassFigure } from '@/components/figures/pass/figure'
import { B, Page, Points, SectionHead, container } from '@/components/site/parts'

export const Route = createFileRoute('/details')({
  head: () => ({ meta: [{ title: 'Ion - details' }, { name: 'description', content: 'Limits, permissions, file formats, dictation and the phone app: how Ion works in detail.' }] }),
  component: Details,
})

function Details() {
  return (
    <Page>
      <section aria-labelledby="details-title" className="border-b border-rule pt-14 pb-20 sm:pt-20 sm:pb-28">
        <div className={container}>
          <h1 id="details-title" className="display display-lg max-w-[14ch]">
            The parts under the <B>hood</B>
          </h1>
          <p className="mt-6 max-w-[60ch] text-[17px] leading-[1.6] text-ink-2">Exact limits, permissions and formats, for when you want to know before you trust it.</p>
        </div>
      </section>
      <Teams />
      <Files />
      <Apps />
      <SpeechAndPhone />
    </Page>
  )
}

const LIMIT_ROWS: Array<[string, string, string]> = [
  ['Work items', '64', '1-256'],
  ['Parallel tasks', '4', '1-16'],
  ['Delegation depth', '8', '1-16'],
  ['Attempts', '2', '1-8'],
  ['Rework rounds', '2', '0-8'],
  ['Model calls', '64', '1-4,096'],
  ['Token budget', '2,000,000', 'up to 1B'],
  ['Timeout', '60 min', '1 min-7 days'],
]

function Teams() {
  return (
    <section id="teams" aria-labelledby="teams-title" className="border-b border-rule bg-canvas py-20 sm:py-28">
      <div className={container}>
        <SectionHead id="teams-title" title={<>How a team <B>run</B> moves</>}>
          Agents report to a lead. Tickets clip onto the rail, light a station while an agent works, and stop at the pass for review.
        </SectionHead>
        <div className="mt-14 grid grid-cols-1 gap-12 lg:grid-cols-12">
          <figure className="min-w-0 lg:col-span-7">
            <PassFigure />
            <figcaption className="mt-3 text-[13px] text-quiet">Drawing of one run. It is not a picture of the app.</figcaption>
          </figure>
          <div className="lg:col-span-5">
            <h3 className="text-[17px] font-semibold text-ink">Limits for every run</h3>
            <p className="mt-1.5 text-[15px] leading-[1.6] text-ink-2">A run pins its team, profiles and limits when it starts. These are the defaults, and the range each one accepts.</p>
            <table className="mt-5 w-full border-collapse text-left">
              <thead>
                <tr className="border-b border-ink text-[12px] tracking-[0.06em] text-quiet uppercase">
                  <th scope="col" className="py-2 font-medium">Limit</th>
                  <th scope="col" className="py-2 text-right font-medium">Default</th>
                  <th scope="col" className="py-2 text-right font-medium">Range</th>
                </tr>
              </thead>
              <tbody>
                {LIMIT_ROWS.map(([name, value, range]) => (
                  <tr key={name} className="border-b border-rule">
                    <th scope="row" className="py-2.5 text-[15px] font-medium text-ink">
                      {name}
                    </th>
                    <td className="mono py-2.5 text-right text-[14px] text-ink">{value}</td>
                    <td className="mono py-2.5 text-right text-[13px] text-quiet">{range}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
        <Points
          items={[
            ['Started once', 'However many times a task is woken, one agent picks it up, once. A crash or a restart asks you before anything repeats.'],
            ['Reviewed by default', 'A lead accepts a result or sends it back with findings. After the last allowed round, the agent reports a blocker instead of trying again.'],
            ['Stop means stop', 'Stopping a run halts new work and cancels every agent below it. Anything uncertain is checked first and never repeated blindly.'],
          ]}
        />
      </div>
    </section>
  )
}

function Files() {
  return (
    <section id="files" aria-labelledby="files-title" className="border-b border-rule py-20 sm:py-28">
      <div className={container}>
        <SectionHead id="files-title" title={<>Every output in one <B>library</B></>}>
          What agents make lands in one place, linked to the task and project it came from. Search it, filter it, and save the exact original.
        </SectionHead>
        <Points
          items={[
            ['Read it before you trust it', 'HTML opens in a checked reading view or as source, with no way out to the web. PDFs page and zoom.'],
            ['Exact originals', 'HTML, Markdown, text, CSV, JSON, SVG, XML and YAML keep their originals. PDF, Office and image files are saved with a digest of their exact bytes.'],
            ['Publish a page, if you want to', 'Build it on your computer, review it, then upload it with an optional Ion account. Pages are static, so no server code runs.'],
          ]}
        />
      </div>
    </section>
  )
}

const GRANTS: Array<[string, Array<'grant' | 'ask' | 'none'>]> = [
  ['Lead', ['grant', 'ask', 'none']],
  ['Engineer', ['grant', 'none', 'none']],
  ['Writer', ['none', 'ask', 'ask']],
]

function Apps() {
  return (
    <section aria-labelledby="apps-title" className="border-b border-rule bg-canvas py-20 sm:py-28">
      <div className={container}>
        <SectionHead id="apps-title" title={<>Apps with <B>exact</B> grants</>}>
          Connect apps through Composio if you want to, then grant each agent only the apps, actions and connected accounts it needs. Consequential actions wait for your approval, and every call leaves a receipt.
        </SectionHead>
        <figure className="mt-14">
          <div className="overflow-hidden rounded-[20px] bg-white shadow-[var(--shadow-ticket)]">
            <table className="w-full table-fixed border-collapse text-left">
              <thead>
                <tr className="border-b border-rule text-[12px] tracking-[0.04em] text-quiet uppercase">
                  <th scope="col" className="w-[25%] px-4 py-3 font-medium sm:w-[28%] sm:px-6">Agent</th>
                  {['GitHub · open issue', 'Slack · post message', 'Gmail · send draft'].map((action) => (
                    <th key={action} scope="col" className="px-2 py-3 font-medium sm:px-4">
                      {action}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {GRANTS.map(([agent, cells]) => (
                  <tr key={agent} className="border-b border-rule last:border-b-0">
                    <th scope="row" className="px-4 py-4 text-[15px] font-semibold text-ink sm:px-6">
                      {agent}
                    </th>
                    {cells.map((cell, index) => (
                      <td key={index} className="px-2 py-4 sm:px-4">
                        <div className="flex min-h-7 items-center">
                          {cell === 'grant' ? (
                            <span className="inline-flex items-center gap-1.5 text-[13px] font-medium text-leaf">
                              <Check className="size-4" strokeWidth={2} aria-hidden="true" />
                              Granted
                            </span>
                          ) : cell === 'ask' ? (
                            <span className="inline-flex items-center rounded-full bg-lime px-2 py-0.5 text-[12px] font-semibold whitespace-nowrap text-lime-ink">
                              Approve<span className="hidden sm:inline">&nbsp;each</span>
                            </span>
                          ) : (
                            <span className="text-[13px] whitespace-nowrap text-[#9aa197]">No access</span>
                          )}
                        </div>
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <figcaption className="mt-3 text-[13px] text-quiet">Illustration of per-agent grants. Available apps and actions come from your live Composio catalog.</figcaption>
        </figure>
      </div>
    </section>
  )
}

function SpeechAndPhone() {
  return (
    <section aria-label="Local dictation and the Android companion">
      <div className={`${container} grid grid-cols-1 lg:grid-cols-2`}>
        <div className="border-rule py-20 sm:py-24 lg:border-r lg:pr-12">
          <h2 className="display display-md">
            Dictate, <B>locally</B>
          </h2>
          <p className="mt-6 max-w-[48ch] text-[17px] leading-[1.6] text-ink-2">
            Press the mic, speak, press Stop. A small speech model runs on your own processor, so there is no key, no fee and no upload. It downloads once and is checked before use.
          </p>
          <dl className="mt-8 grid grid-cols-[auto_1fr] gap-x-6 border-t border-ink text-[15px]">
            {[
              ['Model', 'NVIDIA Parakeet, 110M, Q8'],
              ['Download', '146 MB, SHA-256 verified'],
              ['Language', 'English, with punctuation'],
              ['Phone', 'Transcribed on the paired desktop'],
            ].map(([term, value]) => (
              <div key={term} className="col-span-2 grid grid-cols-subgrid border-b border-rule py-3">
                <dt className="text-quiet">{term}</dt>
                <dd className="mono text-[14px] text-ink">{value}</dd>
              </div>
            ))}
          </dl>
        </div>
        <div className="py-20 sm:py-24 lg:pl-12">
          <h2 className="display display-md">
            Ion in your <B>pocket</B>
          </h2>
          <p className="mt-6 max-w-[48ch] text-[17px] leading-[1.6] text-ink-2">
            The Android companion pairs with your desktop or a gateway you run. Read tasks and files, answer questions, and start, steer or stop work on any agent your desktop has.
          </p>
          <p className="mt-4 max-w-[48ch] text-[15px] leading-[1.6] text-quiet">The work itself stays on your computer. The board and account settings are on the desktop.</p>
        </div>
      </div>
    </section>
  )
}
