/// <reference types="vite/client" />
import {
  HeadContent,
  Outlet,
  Scripts,
  createRootRouteWithContext,
} from '@tanstack/react-router'
import type { QueryClient } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import appCss from '@/styles.css?url'

// Set only when an Ion domain has actually been chosen.
const SITE_URL = import.meta.env.VITE_ION_SITE_URL?.replace(/\/$/, '')
const TITLE = 'Ion - an agency of agents, from idea to launch and upkeep'
const DESCRIPTION =
  'Tell it the idea. A crew of agents researches, designs, builds, tests and launches it on your own computer, then looks after it, with the AI plans you already have. Free and open source.'

export const Route = createRootRouteWithContext<{
  queryClient: QueryClient
}>()({
  head: () => ({
    meta: [
      { charSet: 'utf-8' },
      { name: 'viewport', content: 'width=device-width, initial-scale=1' },
      { title: TITLE },
      { name: 'description', content: DESCRIPTION },
      { property: 'og:title', content: TITLE },
      { property: 'og:description', content: DESCRIPTION },
      { property: 'og:type', content: 'website' },
      ...(SITE_URL ? [
        { property: 'og:url', content: SITE_URL },
        { property: 'og:image', content: `${SITE_URL}/app/share.jpg` },
      ] : []),
      { property: 'og:site_name', content: 'Ion' },
      { name: 'twitter:card', content: SITE_URL ? 'summary_large_image' : 'summary' },
      {
        name: 'theme-color',
        content: '#ffffff',
      },
    ],
    links: [
      { rel: 'preload', href: '/fonts/jetbrains-mono-latin-wght-normal.woff2', as: 'font', type: 'font/woff2', crossOrigin: 'anonymous' },
      { rel: 'stylesheet', href: appCss },
      { rel: 'icon', type: 'image/svg+xml', href: '/ion-favicon.svg' },
      { rel: 'icon', type: 'image/png', href: '/favicon.png' },
      { rel: 'apple-touch-icon', sizes: '180x180', href: '/apple-touch-icon.png' },
      ...(SITE_URL ? [{ rel: 'canonical', href: SITE_URL }] : []),
    ],
  }),
  component: RootComponent,
})

function RootComponent() {
  return (
    <RootDocument>
      <Outlet />
    </RootDocument>
  )
}

function RootDocument({ children }: { children: ReactNode }) {
  return (
    <html lang="en" suppressHydrationWarning>
      <head>
        <HeadContent />
      </head>
      <body>
        {children}
        <Scripts />
      </body>
    </html>
  )
}
