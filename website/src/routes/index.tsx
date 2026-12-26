import { useRef, useState, type KeyboardEvent } from 'react'
import { createFileRoute } from '@tanstack/react-router'
import { ArrowUpRight, Check, Copy, Download, Monitor, Smartphone } from 'lucide-react'
import { releases, formatSize } from '@/lib/release'
import { Accordion, AccordionContent, AccordionItem, AccordionTrigger } from '@/components/ui/accordion'
import { B, BlockLink, Mark, Page, Points, SectionHead, Shot, container } from '@/components/site/parts'

export const Route = createFileRoute('/')({ component: Home })

const AGENTS: Array<[string, string | null]> = [
  ['Amp', 'amp'],
  ['Claude Code', 'claude'],
  ['Codex CLI', 'openai'],
  ['Cursor CLI', 'cursor'],
  ['Fx', null],
  ['Grok Build', 'grok'],
  ['Kimi Code', 'kimi'],
  ['OpenCode', 'opencode'],
  ['Pi', 'pi'],
]

function Home() {
  const publishedCount = releases.filter((release) => release.url).length
  return (
    <Page>
      <Hero />
      <Agents />
      <HowItWorks />
      <Launch />
      <Loops />
      <Accounts />
      <Local />
      <Downloads publishedCount={publishedCount} />
      <Faq publishedCount={publishedCount} />
    </Page>
  )
}

function Hero() {
  return (
    <section aria-labelledby="hero-title" className="pt-14 sm:pt-20">
      <div className={container}>
        <div className="grid grid-cols-1 gap-x-10 gap-y-10 lg:grid-cols-12 lg:items-end">
          <h1 id="hero-title" className="display display-xl lg:col-span-8">
            Tell it the idea. Launch a <B>real</B> product
          </h1>
          <div className="lg:col-span-4 lg:pb-2">
            <p className="max-w-[40ch] text-[18px] leading-[1.55] text-ink-2">
              Ion is an agency of agents on your own computer. They research, design, build, test and launch, then find users and look after it, with the AI plans you already pay for. You decide what matters. Free, open source, no account.
            </p>
            <div className="mt-7 flex flex-wrap gap-3">
              <BlockLink href="#downloads">Get Ion for Windows</BlockLink>
              <BlockLink href="#how" tone="grey">
                See how it works
              </BlockLink>
            </div>
            {DESCRIBES_NEXT_RELEASE ? <p className="mt-4 text-[14px] text-quiet">The pictures show the next version. Today's download is older.</p> : null}
          </div>
        </div>
      </div>
      <figure className="glow-field mt-14 border-y border-rule px-4 py-8 sm:mt-20 sm:px-6 sm:py-14">
        <div className="mx-auto max-w-[1280px]">
          <Shot first name="agency" alt="A product in Ion's agency: seven stages from Idea to Care, a question for the owner, the site is up, revenue of the last 30 days, two new comments and two posts ready to publish." />
        </div>
      </figure>
    </section>
  )
}

function Agents() {
  return (
    <section aria-labelledby="agents-title" className="border-b border-rule">
      <div className={`${container} grid grid-cols-1 gap-8 py-12 lg:grid-cols-12 lg:items-center`}>
        <h2 id="agents-title" className="text-[15px] leading-[1.5] font-semibold text-ink lg:col-span-3">
          Works with the agent CLIs you already use.
          <span className="mt-1 block font-normal text-quiet">Ion detects installed, authenticated CLIs and speaks each one's own protocol.</span>
        </h2>
        <ul className="grid grid-cols-2 border-t border-l border-rule sm:grid-cols-3 lg:col-span-9 lg:grid-cols-9">
          {AGENTS.map(([name, mark]) => (
            <li key={name} className="flex min-h-[84px] flex-col justify-between gap-3 border-r border-b border-rule p-3">
              {mark ? <Mark name={mark} className="size-5 text-ink" /> : <span className="mono text-[15px] leading-5 font-semibold text-ink">fx</span>}
              <span className="text-[13px] font-medium text-ink-2">{name}</span>
            </li>
          ))}
        </ul>
      </div>
    </section>
  )
}

const VIEWS = [
  {
    id: 'home',
    title: 'Say what you want',
    text: 'Write an idea and hand over the whole product. Or ask for one thing: a feature, a design, a video, a launch, or a routine that repeats.',
    alt: "Ion's home page: one box to ask for anything, starting points such as Product, Build, Design, Video and Marketing, and the work that waits for you.",
  },
  {
    id: 'crew',
    title: 'A crew takes it on',
    text: 'A director, five leads and their people. Everyone hands their work to the one they report to, who looks at the files and sends it back or passes it. You always see who does what.',
    alt: 'The crew: a director above product, design, engineering, marketing and an analyst. The writer, support and operations are working on a task each.',
  },
  {
    id: 'board',
    title: 'Nothing gets lost',
    text: 'Every task is on the board, with who has it and what it waits for. Each one is done in its own copy of the project, so nobody edits your files underneath you.',
    alt: 'The board, with tasks in Backlog, Ready, Working, Needs you and Review. The director asks which of two wishes comes first.',
  },
  {
    id: 'assets',
    title: 'See what they make',
    text: 'Pictures, video, audio, 3D files and pages from your projects sit in one place, next to the documents agents write. Open one, or use it in the next task.',
    alt: 'The Assets page: map artwork, two versions of a download screen, a poster and an app icon as pictures, with a video, a sound, a web page and a 3D file.',
  },
  {
    id: 'chat',
    title: 'You have the last word',
    text: 'Anything public, paid or hard to undo waits for your yes. Accept a result, or say what to change. The whole conversation stays open to you.',
    alt: 'A finished task: search now answers in 40 ms instead of 610 ms, a table of the numbers, and the three files that changed.',
  },
] as const

function HowItWorks() {
  const [active, setActive] = useState(0)
  const tabs = useRef<Array<HTMLButtonElement | null>>([])
  const move = (event: KeyboardEvent) => {
    const last = VIEWS.length - 1
    const next = { ArrowDown: active === last ? 0 : active + 1, ArrowRight: active === last ? 0 : active + 1, ArrowUp: active === 0 ? last : active - 1, ArrowLeft: active === 0 ? last : active - 1, Home: 0, End: last }[event.key]
    if (next === undefined) return
    event.preventDefault()
    setActive(next)
    tabs.current[next]?.focus()
  }
  return (
    <section id="how" aria-labelledby="how-title" className="border-b border-rule bg-canvas py-20 sm:py-28">
      <div className={container}>
        <SectionHead id="how-title" title={<>From idea to <B>upkeep</B></>}>
          One idea is enough to start. The agents, their tasks and their order are set up for you, and every one of them can be changed.
        </SectionHead>
        <div className="mt-14 grid grid-cols-1 gap-8 lg:grid-cols-12 lg:gap-12">
          <div role="tablist" aria-labelledby="how-title" aria-orientation="vertical" className="lg:col-span-4" onKeyDown={move}>
            {VIEWS.map((view, index) => (
              <button
                key={view.id}
                ref={(element) => {
                  tabs.current[index] = element
                }}
                type="button"
                role="tab"
                id={`how-tab-${view.id}`}
                aria-controls="how-panel"
                aria-selected={active === index}
                tabIndex={active === index ? 0 : -1}
                onClick={() => setActive(index)}
                className="how-tab grid w-full grid-cols-[48px_1fr] gap-x-3 border-t border-ink py-5 text-left last:border-b"
              >
                <span className="mono pt-0.5 text-[13px] text-quiet">0{index + 1}</span>
                <span>
                  <span className="block text-[17px] font-semibold tracking-[-0.01em] text-ink">{view.title}</span>
                  <span className="mt-1.5 block text-[15px] leading-[1.6] text-ink-2">{view.text}</span>
                </span>
              </button>
            ))}
          </div>
          <div id="how-panel" role="tabpanel" aria-labelledby={`how-tab-${VIEWS[active]!.id}`} className="min-w-0 lg:col-span-8">
            <Shot key={VIEWS[active]!.id} name={VIEWS[active]!.id} alt={VIEWS[active]!.alt} />
          </div>
        </div>
      </div>
    </section>
  )
}

/** The stages of `crates/waku-protocol/src/agency/blueprint.json`. */
const STAGES: Array<[string, string]> = [
  ['Idea', 'Who needs it, how it earns money, and what the first version has to do.'],
  ['Design', 'A name, a look, a voice and screens to build from.'],
  ['Build', 'The first version, made in tasks that build on each other.'],
  ['Check', 'Someone uses it like a stranger. Someone else looks for security holes.'],
  ['Launch', 'Where it runs, one command to deploy and one to go back, and the words for it.'],
  ['Grow', 'Two places to be heard, and posts for every week.'],
  ['Care', 'Updates, backups, answers, a weekly report. Every month faster, cheaper and safer.'],
]

function Launch() {
  return (
    <section id="launch" aria-labelledby="launch-title" className="border-b border-rule py-20 sm:py-28">
      <div className={container}>
        <SectionHead id="launch-title" title={<>It does not stop at <B>launch</B></>}>
          Seven stages, each with its own people. You open the next one, or let Ion go on by itself until something needs you.
        </SectionHead>
        <ol className="mt-14 grid grid-cols-1 border-t border-l border-rule sm:grid-cols-2 lg:grid-cols-4">
          {STAGES.map(([name, about], index) => (
            <li key={name} className="border-r border-b border-rule p-5">
              <p className="mono text-[13px] text-quiet">0{index + 1}</p>
              <p className="mt-2 text-[17px] font-semibold text-ink">{name}</p>
              <p className="mt-1.5 text-[14px] leading-[1.55] text-ink-2">{about}</p>
            </li>
          ))}
          <li className="border-r border-b border-rule bg-lime p-5 text-lime-ink">
            <p className="text-[17px] font-semibold">Bring your own plan</p>
            <p className="mt-1.5 text-[14px] leading-[1.55]">The crew and its tasks are one file. Copy it into a project and change who is there and what they do.</p>
          </li>
        </ol>
        <Points
          items={[
            ['Posts wait for you', 'Ion posts to Bluesky, Mastodon, Discord, Telegram and DEV with your own keys, once you say so. X, LinkedIn, Reddit, Hacker News and Product Hunt open with the text filled in.'],
            ['Hear what people say', 'Hacker News, Stack Overflow, App Store reviews, GitHub issues and Bluesky, in one list. Your crew reads it too, and proposes what to do about it.'],
            ['Is it up, does it earn', 'Ion checks your site every ten minutes. Connect Stripe with a key that can only read, and see the last 30 days against the 30 before.'],
          ]}
        />
      </div>
    </section>
  )
}

/** The loops that ship with Ion; see `crates/waku-protocol/src/workflow_files`. */
const READY_MADE: Array<[string, string]> = [
  ['Build a feature', 'Build, check and review until the tests pass.'],
  ['Fix a bug', 'Reproduce it with a failing test first, then fix it.'],
  ['Strengthen the tests', 'Find untested behaviour and cover it.'],
  ['Review and improve', 'Review the current branch and fix what the review finds.'],
  ['Design a screen', 'Design, build and critique until it holds up.'],
  ['Research a question', 'Collect sources, write it up, and check every claim.'],
  ['Make a video or audio piece', 'Script it, render it, and check the result.'],
  ['Improve a model or prompt', 'Change one thing, measure it, and keep what helps.'],
]

function Loops() {
  return (
    <section id="loops" aria-labelledby="loops-title" className="border-b border-rule py-20 sm:py-28">
      <div className={container}>
        <SectionHead id="loops-title" title={<>Loops that end when it <B>works</B></>}>
          Build, check, review, and go round again until it passes. A stage can be one agent, several side by side, a whole team, or commands Ion runs itself.
        </SectionHead>
        <figure className="mt-14">
          <Shot name="loops" alt="Three loops as rows of stages. Build a feature goes from Build to Check to Review and ends with an approval." />
        </figure>
        <Points
          items={[
            ['Checks decide, not promises', 'Ion runs your tests itself and reads the exit codes. An agent can never just say that they passed.'],
            ['Rounds have a limit', 'You decide how often work may go back. When the limit is reached, Ion asks instead of spending more.'],
            ['Commands need your yes', 'Ion shows the exact commands a loop will run in a project and waits until you allow them.'],
          ]}
        />
        <h3 className="mt-16 text-[17px] font-semibold text-ink">Start from one that is ready</h3>
        <ul className="mt-5 grid grid-cols-1 border-t border-l border-rule sm:grid-cols-2 lg:grid-cols-4">
          {READY_MADE.map(([name, about]) => (
            <li key={name} className="border-r border-b border-rule p-5">
              <p className="text-[15px] font-semibold text-ink">{name}</p>
              <p className="mt-1.5 text-[14px] leading-[1.55] text-ink-2">{about}</p>
            </li>
          ))}
        </ul>
      </div>
    </section>
  )
}

function Accounts() {
  return (
    <section id="accounts" aria-labelledby="accounts-title" className="border-b border-rule bg-canvas py-20 sm:py-28">
      <div className={container}>
        <SectionHead id="accounts-title" title={<>Use the plans you <B>already</B> pay for</>}>
          Add several Claude Code and Codex logins and choose one for each task or agent. Ion remembers which folder a login is in. It never copies the login.
        </SectionHead>
        <Points
          items={[
            ['Ion asks before it switches', 'When a plan runs out, continue the task with another account or another agent. It gets a note about the work so far, which you can edit first.'],
            ['A budget for every agent', 'Set monthly limits on tokens, minutes and runs, for an agent or a project. Ion warns at 80% and stops new work at 100%, unless you allow more.'],
            ['Unknown stays unknown', 'Some agents do not report the tokens they used. Ion says so instead of showing zero.'],
          ]}
        />
      </div>
    </section>
  )
}

function Local() {
  return (
    <section id="local" aria-labelledby="local-title" className="ion-night bg-night py-20 text-night-text sm:py-28">
      <div className={container}>
        <div className="grid grid-cols-1 gap-12 lg:grid-cols-12 lg:items-end">
          <h2 id="local-title" className="display display-lg lg:col-span-7">
            Yours, <B>free</B> and local
          </h2>
          <p className="max-w-[46ch] text-[17px] leading-[1.6] text-night-quiet lg:col-span-5 lg:justify-self-end">
            Ion is open source and has no subscription. Your agents use the logins they already have, and anything that could cost money is off until you turn it on.
          </p>
        </div>
        <div className="mt-14 grid grid-cols-1 gap-x-10 gap-y-14 lg:grid-cols-12">
          <dl className="grid grid-cols-1 content-start gap-y-6 lg:col-span-7">
            {[
              ['Account', 'None. There is nothing to sign in to, and no Ion server.'],
              ['Your work', 'Projects, conversations, the board and budgets are files on your computer.'],
              ['Network', 'Agents talk to their own providers, as they do in a terminal. Anonymous usage counts are off unless you turn them on.'],
              ['Models', 'Bring a model of your own: Ion’s built-in agent works with Ollama, LM Studio and any OpenAI-compatible server, at no cost.'],
              ['Extras', 'Hosted models such as Nebius Token Factory work with your own key. Nothing needs them.'],
            ].map(([term, text]) => (
              <div key={term} className="grid grid-cols-1 gap-2 border-t border-night-rule pt-5 sm:grid-cols-[140px_1fr]">
                <dt className="mono text-[13px] tracking-[0.04em] text-lime uppercase">{term}</dt>
                <dd className="text-[16px] leading-[1.6] text-night-text">{text}</dd>
              </div>
            ))}
          </dl>
          <div className="rounded-[20px] bg-night-2 p-5 shadow-[var(--shadow-night)] sm:p-7 lg:col-span-5 lg:self-start">
            <h3 className="text-[17px] font-semibold">Also on your other computers</h3>
            <ul className="mt-5 space-y-4 text-[15px] leading-[1.6]">
              {[
                ['Over your own SSH', 'Open another PC (Windows, Mac or Linux) or a rented server in its own window. No port to open, nothing to sign up for.'],
                ['Work goes on', 'Close the laptop and the agents there continue. The window catches up when you return.'],
                ['Sign-ins stay put', 'Agents use the accounts on that computer. Yours are never copied.'],
              ].map(([title, text]) => (
                <li key={title} className="border-t border-night-rule pt-4 first:border-t-0 first:pt-0">
                  <span className="font-medium text-night-text">{title}</span>
                  <span className="mt-1 block text-night-quiet">{text}</span>
                </li>
              ))}
            </ul>
          </div>
        </div>
      </div>
    </section>
  )
}

// Set to false in the change that publishes a build with the features above.
const DESCRIBES_NEXT_RELEASE = true

function Downloads({ publishedCount }: { publishedCount: number }) {
  const [copied, setCopied] = useState<string | null>(null)
  const copy = (sha: string) => {
    void navigator.clipboard.writeText(sha).then(() => {
      setCopied(sha)
      setTimeout(() => setCopied(null), 2400)
    })
  }
  return (
    <section id="downloads" aria-labelledby="downloads-title" className="border-b border-rule bg-canvas py-20 sm:py-28">
      <div className={container}>
        <SectionHead id="downloads-title" title={<>Get <B>Ion</B></>}>
          {publishedCount
            ? 'Check the version, size and SHA-256 before you install. A platform without a published build stays unavailable.'
            : 'These are the verified local builds. Public hosting is not configured yet, so the download buttons switch on once a release URL is published.'}
        </SectionHead>
        {DESCRIBES_NEXT_RELEASE ? (
          <p className="mt-10 max-w-[72ch] rounded-[14px] bg-white p-5 text-[15px] leading-[1.6] text-ink-2 shadow-[var(--shadow-ticket)]">
            <strong className="font-semibold text-ink">This page describes the next version.</strong> The builds below are older. They still ask for an Ion account, and they do not have the board, loops, several accounts, budgets, local models or other computers yet. They cannot update themselves either, so install the next version by hand once.
          </p>
        ) : null}
        <div className="mt-10 grid grid-cols-1 gap-4 md:grid-cols-2">
          {releases.map((release) => {
            const windows = release.platform === 'windows'
            const Icon = windows ? Monitor : Smartphone
            return (
              <article key={release.platform} className="ticket flex flex-col overflow-hidden rounded-[20px]">
                <div className="flex items-start justify-between gap-4 p-6 sm:p-7">
                  <div className="flex items-center gap-3">
                    <span className="flex size-11 items-center justify-center rounded-[12px] bg-canvas text-ink">
                      <Icon className="size-5" strokeWidth={1.75} aria-hidden="true" />
                    </span>
                    <div>
                      <h3 className="text-[22px] font-semibold tracking-[-0.02em] text-ink">{release.name}</h3>
                      <p className="text-[14px] text-ink-2">{windows ? 'Desktop IDE' : 'Companion app'}</p>
                    </div>
                  </div>
                  <span className="mono rounded-full bg-canvas px-2.5 py-1 text-[13px] text-ink">v{release.version}</span>
                </div>
                <dl className="mono grid grid-cols-1 border-y border-dashed border-rule text-[13px] sm:grid-cols-3">
                  {[
                    ['Format', release.format],
                    ['Arch', release.architecture],
                    ['Size', formatSize(release.bytes)],
                  ].map(([term, value]) => (
                    <div key={term} className="flex items-baseline justify-between gap-4 border-b border-dashed border-rule px-6 py-2.5 last:border-b-0 sm:block sm:border-r sm:border-b-0 sm:px-7 sm:py-3 sm:last:border-r-0">
                      <dt className="text-[11px] tracking-[0.06em] text-quiet uppercase">{term}</dt>
                      <dd className="text-right text-ink sm:mt-1 sm:text-left">{value}</dd>
                    </div>
                  ))}
                </dl>
                <div className="flex flex-1 flex-col p-6 sm:p-7">
                  <p className="text-[15px] leading-[1.6] text-ink-2">{release.notes}</p>
                  <div className="mt-auto pt-6">
                    <div className="flex items-center justify-between gap-3">
                      <span className="text-[12px] tracking-[0.06em] text-quiet uppercase">SHA-256</span>
                      <button
                        type="button"
                        onClick={() => copy(release.sha256)}
                        className="inline-flex min-h-9 items-center gap-1.5 rounded-lg px-2 text-[13px] font-medium text-leaf transition-[scale,background-color] duration-150 ease-out active:scale-[0.96] [@media(hover:hover)]:hover:bg-[#e9f3dc]"
                      >
                        {copied === release.sha256 ? <Check className="size-4" strokeWidth={2} aria-hidden="true" /> : <Copy className="size-4" strokeWidth={1.75} aria-hidden="true" />}
                        <span aria-live="polite">{copied === release.sha256 ? 'Copied' : 'Copy'}</span>
                      </button>
                    </div>
                    <code className="mono mt-1.5 block rounded-[10px] bg-canvas px-3 py-2.5 text-[12px] leading-[1.5] break-all text-ink">{release.sha256}</code>
                  </div>
                  <div className="mt-6">
                    {release.url ? (
                      <a href={release.url} className="block-link w-full" data-tone="lime">
                        <span className="inline-flex items-center gap-2">
                          <Download className="size-[18px]" strokeWidth={2} aria-hidden="true" />
                          Download {windows ? 'Windows installer' : 'Android APK'}
                        </span>
                        <ArrowUpRight className="size-[18px]" strokeWidth={2} aria-hidden="true" />
                      </a>
                    ) : (
                      <>
                        <button type="button" disabled className="block-link w-full cursor-not-allowed bg-[#e9ebe6] text-[#7d847a]">
                          <span className="inline-flex items-center gap-2">
                            <Download className="size-[18px]" strokeWidth={2} aria-hidden="true" />
                            {windows ? 'Installer' : 'APK'} not published yet
                          </span>
                        </button>
                        <p className="mt-2 text-[13px] text-quiet">Verified on disk. Waiting for a public HTTPS release URL.</p>
                      </>
                    )}
                  </div>
                </div>
              </article>
            )
          })}
        </div>
      </div>
    </section>
  )
}

const QUESTIONS: Array<[string, string]> = [
  ['Is Ion free?', 'Yes. Ion is open source under GPL-3.0, with no subscription and no paid tier. You keep paying for the agent plans you choose to use, exactly as you do today.'],
  ['Do I need an account?', 'No. Ion uses the agent CLIs installed and signed in on your computer. There is no Ion account and no Ion server.'],
  [
    'Which agents does Ion run?',
    'Ion finds Amp, Claude Code, Codex CLI, Cursor CLI, Fx, Grok Build, Kimi Code, OpenCode and Pi. All of them run ordinary tasks. Some cannot join a team yet; they still work on their own and in loops.',
  ],
  ['Can it really launch a product by itself?', 'It does the work, you give the permission. The crew plans, builds, tests, writes and prepares the launch. It never signs up for a service, pays or publishes by itself: it asks you for exactly that. How good the product gets still depends on the models you use and the answers you give.'],
  ['Can I use more than one Claude or Codex plan?', 'Yes. Add each login once and choose it per task or agent. A conversation stays with the account that started it. Ion never switches accounts by itself, and each provider’s own terms still apply.'],
  ['Can an agent break my project?', 'Loops and board tasks work in their own Git worktree and leave your files alone until the result is accepted. In a folder without Git there is no separate copy, so only one board task runs there at a time. How much an agent may do without asking is your choice.'],
  ['Where does my work go?', 'It stays on your computer. Agents send what they need to their own providers, as they do in a terminal. Desktop dictation never leaves the machine.'],
  ['What does the Android app connect to?', 'Your own desktop, on your network or over a private network such as Tailscale. It is a companion, not a separate IDE. Phone dictation is written down by that desktop.'],
  ['How do I install Ion on Android?', 'Download the latest APK from this page, then open it in your phone’s Files app. Allow installation from that source if Android asks. Install it over your existing Ion app to keep its settings. The download is for ARM64 phones running Android 7.0 or newer.'],
  ['What happened to Nebius?', 'It is now one optional model provider among others. If you have a Token Factory key, it keeps working. Ion no longer needs it for anything, and Ion is not a Nebius product.'],
  ['Why can’t I download Ion yet?', 'The Windows and Android builds are verified locally, but no public download URL is published. The buttons switch on as soon as a verified HTTPS release URL is configured.'],
]

function Faq({ publishedCount }: { publishedCount: number }) {
  const shown = QUESTIONS.filter(([question]) => !publishedCount || !question.startsWith('Why can'))
  return (
    <section id="faq" aria-labelledby="faq-title" className="py-20 sm:py-28">
      <div className={`${container} grid grid-cols-1 gap-12 lg:grid-cols-12`}>
        <h2 id="faq-title" className="display display-lg lg:col-span-5">
          Questions, <B>answered</B>
        </h2>
        <Accordion className="border-t border-ink lg:col-span-7">
          {shown.map(([question, answer]) => (
            <AccordionItem key={question} value={question} className="border-b border-rule">
              <AccordionTrigger className="min-h-14 items-center py-4 text-[17px] font-semibold text-ink hover:no-underline">{question}</AccordionTrigger>
              <AccordionContent className="pb-5 text-[16px] leading-[1.6] text-ink-2">{answer}</AccordionContent>
            </AccordionItem>
          ))}
        </Accordion>
      </div>
    </section>
  )
}
