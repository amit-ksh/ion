import type { CSSProperties, ReactNode } from 'react'
import { ArrowUpRight } from 'lucide-react'

export const container = 'mx-auto w-full max-w-[1440px] px-4 sm:px-6 lg:px-10'

const NAV = [
  ['How it works', '/#how'],
  ['After launch', '/#launch'],
  ['Loops', '/#loops'],
  ['Accounts', '/#accounts'],
  ['Free and local', '/#local'],
  ['Download', '/#downloads'],
  ['FAQ', '/#faq'],
  ['Details', '/details'],
] as const

/** The one word of a heading that carries it. */
export function B({ children }: { children: ReactNode }) {
  return <span className="bracket">[{children}]</span>
}

export function BlockLink({ href, tone = 'lime', children }: { href: string; tone?: 'lime' | 'grey' | 'ink' | 'night'; children: ReactNode }) {
  return (
    <a href={href} className="block-link" data-tone={tone}>
      <span>{children}</span>
      <ArrowUpRight className="size-[18px]" strokeWidth={2} aria-hidden="true" />
    </a>
  )
}

export function Mark({ name, className = 'size-4' }: { name: string; className?: string }) {
  return <span className={`provider-mark ${className}`} style={{ maskImage: `url(/providers/${name}.svg)`, WebkitMaskImage: `url(/providers/${name}.svg)` }} aria-hidden="true" />
}

export function SectionHead({ id, title, children }: { id: string; title: ReactNode; children: ReactNode }) {
  return (
    <div className="grid grid-cols-1 gap-x-10 gap-y-6 lg:grid-cols-12 lg:items-end">
      <h2 id={id} className="display display-lg lg:col-span-8">
        {title}
      </h2>
      <div className="max-w-[46ch] text-[17px] leading-[1.6] text-ink-2 lg:col-span-4 lg:justify-self-end">{children}</div>
    </div>
  )
}

export function Points({ items }: { items: Array<[string, string]> }) {
  return (
    <div className="mt-12 grid grid-cols-1 gap-x-10 gap-y-8 border-t border-ink pt-8 md:grid-cols-3">
      {items.map(([title, text]) => (
        <div key={title}>
          <h3 className="text-[17px] font-semibold text-ink">{title}</h3>
          <p className="mt-2 text-[15px] leading-[1.6] text-ink-2">{text}</p>
        </div>
      ))}
    </div>
  )
}

/** Every picture in `public/app` has this size. `left` and `top` are where its phone close-up starts. */
const SHOT = { width: 1822, height: 1093 }
const SHOTS = {
  home: { left: 605, top: 235 },
  agency: { left: 385, top: 60 },
  crew: { left: 945, top: 395 },
  board: { left: 965, top: 120 },
  loops: { left: 345, top: 60 },
  assets: { left: 345, top: 215 },
  chat: { left: 610, top: 290 },
}

/**
 * A picture of the real app. `scripts/seed-demo.ts` fills the copy it was taken from.
 * A phone is too narrow for the whole window, so it gets a readable part of it.
 */
export function Shot({ name, alt, first = false }: { name: keyof typeof SHOTS; alt: string; first?: boolean }) {
  return (
    <div className="shot">
      <img
        src={`/app/${name}.webp`}
        alt={alt}
        {...SHOT}
        loading={first ? 'eager' : 'lazy'}
        fetchPriority={first ? 'high' : undefined}
        decoding="async"
        style={{ '--left': SHOTS[name].left, '--top': SHOTS[name].top } as CSSProperties}
      />
    </div>
  )
}

export function Page({ children }: { children: ReactNode }) {
  return (
    <div className="ion-site min-h-dvh bg-white text-ink">
      <a className="skip-link" href="#main">
        Skip to content
      </a>
      <Nav />
      <main id="main">{children}</main>
      <Footer />
    </div>
  )
}

function Nav() {
  return (
    <header className="sticky top-0 z-40 border-b border-rule bg-white">
      <div className={`${container} flex h-16 items-center justify-between gap-6`}>
        <a href="/" aria-label="Ion home" className="inline-flex items-center gap-2.5">
          <span className="flex size-8 items-center justify-center rounded-[9px] bg-lime text-lime-ink">
            <span className="ion-mark size-5" aria-hidden="true" />
          </span>
          <span className="text-[20px] font-semibold tracking-[-0.02em]">ion</span>
        </a>
        <nav aria-label="Main" className="hidden items-center gap-1 lg:flex">
          {NAV.map(([label, href]) => (
            <a key={href} href={href} className="text-link inline-flex min-h-11 items-center px-3 text-[13px] font-medium tracking-[0.06em] text-ink-2 uppercase">
              {label}
            </a>
          ))}
        </nav>
        <BlockLink href="/#downloads">Get Ion</BlockLink>
      </div>
    </header>
  )
}

function Footer() {
  return (
    <footer className="ion-night bg-night text-night-text">
      <div className={`${container} pt-20`}>
        <div className="grid grid-cols-1 gap-12 md:grid-cols-12">
          <p className="max-w-[36ch] text-[17px] leading-[1.6] text-night-quiet md:col-span-5">The coding agents you already have, working as one team on your own computer. Free and open source, built in Rust with GPUI.</p>
          <nav aria-label="Footer" className="md:col-span-4">
            <ul className="columns-2 gap-8 text-[14px]">
              {[...NAV, ['Source code', 'https://github.com/amit-ksh/ion'] as const].map(([label, href]) => (
                <li key={href}>
                  <a href={href} className="inline-flex min-h-10 items-center text-night-text [@media(hover:hover)]:hover:text-lime">
                    {label}
                  </a>
                </li>
              ))}
            </ul>
          </nav>
          <div className="md:col-span-3 md:justify-self-end">
            <a href="/#downloads" className="block-link min-h-[120px] w-full min-w-[220px] flex-col items-start justify-between py-4" data-tone="lime">
              <ArrowUpRight className="size-5 self-end" strokeWidth={2} aria-hidden="true" />
              <span>Get Ion</span>
            </a>
          </div>
        </div>
        <div className="@container mt-20">
          <p aria-hidden="true" className="display pb-[0.1em] text-[length:calc(100cqw/2.4)] leading-[0.8] tracking-[-0.06em] whitespace-nowrap select-none">
            <span className="text-lime">[</span>ION<span className="text-lime">]</span>
          </p>
        </div>
        <div className="flex flex-wrap items-center justify-between gap-3 border-t border-night-rule py-6 text-[13px] text-night-quiet">
          <span>© 2026 Ion · GPL-3.0</span>
          <span>Windows desktop · Android companion</span>
        </div>
      </div>
    </footer>
  )
}
