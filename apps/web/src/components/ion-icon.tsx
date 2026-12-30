import type { ProviderKind } from '@ion/client'

export const ION_ICONS = {
  alert: 'i-ion-alert',
  appearance: 'i-ion-appearance',
  arrowDown: 'i-ion-arrow-down',
  arrowLeft: 'i-ion-arrow-left',
  arrowRight: 'i-ion-arrow-right',
  arrowUp: 'i-ion-arrow-up',
  arrowUpRight: 'i-ion-arrow-up-right',
  bot: 'i-ion-bot',
  chartColumn: 'i-ion-chart-column',
  check: 'i-ion-check',
  chevronDown: 'i-ion-chevron-down',
  chevronRight: 'i-ion-chevron-right',
  cloudUpload: 'i-ion-cloud-upload',
  command: 'i-ion-command',
  compose: 'i-ion-compose',
  copy: 'i-ion-copy',
  cornerDownRight: 'i-ion-corner-down-right',
  ellipsis: 'i-ion-ellipsis',
  eye: 'i-ion-eye',
  eyeOff: 'i-ion-eye-off',
  file: 'i-ion-file',
  fileDiff: 'i-ion-file-diff',
  folder: 'i-ion-folder',
  folderNew: 'i-ion-folder-new',
  fork: 'i-ion-fork',
  gauge: 'i-ion-gauge',
  gitBranch: 'i-ion-git-branch',
  gitCommitHorizontal: 'i-ion-git-commit-horizontal',
  globe: 'i-ion-globe',
  github: 'i-ion-github',
  hourglass: 'i-ion-hourglass',
  info: 'i-ion-info',
  laptop: 'i-ion-laptop',
  list: 'i-ion-list',
  loaderCircle: 'i-ion-loader-circle',
  lock: 'i-ion-lock',
  lockOpen: 'i-ion-lock-open',
  package: 'i-ion-package',
  paperclip: 'i-ion-paperclip',
  panelLeft: 'i-ion-panel-left',
  panelRight: 'i-ion-panel-right',
  pencil: 'i-ion-pencil',
  plus: 'i-ion-plus',
  queue: 'i-ion-queue',
  rotateCw: 'i-ion-rotate-cw',
  rewind: 'i-ion-rewind',
  search: 'i-ion-search',
  server: 'i-ion-server',
  settings: 'i-ion-settings',
  sparkle: 'i-ion-sparkle',
  star: 'i-ion-star',
  starFilled: 'i-ion-star-filled',
  stop: 'i-ion-stop',
  target: 'i-ion-target',
  stopFilled: 'i-ion-stop-filled',
  terminal: 'i-ion-terminal',
  terminalSquare: 'i-ion-terminal-square',
  trash: 'i-ion-trash',
  wrench: 'i-ion-wrench',
  x: 'i-ion-x',
  zap: 'i-ion-zap',
} as const

export type IonIconName = keyof typeof ION_ICONS

export function IonIcon({
  name,
  className,
  label,
}: {
  name: IonIconName
  className?: string
  label?: string
}) {
  return (
    <span
      aria-hidden={label ? undefined : true}
      aria-label={label}
      className={`inline-grid size-4 shrink-0 place-items-center ${className ?? ''}`}
      role={label ? 'img' : undefined}
    >
      <span
        aria-hidden="true"
        className={ION_ICONS[name]}
        style={{ width: '100%', height: '100%' }}
      />
    </span>
  )
}

const FILE_TYPE_ICONS = {
  angular: 'i-ion-file-type-angular',
  astro: 'i-ion-file-type-astro',
  audio: 'i-ion-file-type-audio',
  babel: 'i-ion-file-type-babel',
  biome: 'i-ion-file-type-biome',
  bun: 'i-ion-file-type-bun',
  c: 'i-ion-file-type-c',
  certificate: 'i-ion-file-type-certificate',
  clojure: 'i-ion-file-type-clojure',
  cmake: 'i-ion-file-type-cmake',
  coffee: 'i-ion-file-type-coffee',
  console: 'i-ion-file-type-console',
  cpp: 'i-ion-file-type-cpp',
  crystal: 'i-ion-file-type-crystal',
  csharp: 'i-ion-file-type-csharp',
  css: 'i-ion-file-type-css',
  dart: 'i-ion-file-type-dart',
  database: 'i-ion-file-type-database',
  deno: 'i-ion-file-type-deno',
  diff: 'i-ion-file-type-diff',
  docker: 'i-ion-file-type-docker',
  editorconfig: 'i-ion-file-type-editorconfig',
  elixir: 'i-ion-file-type-elixir',
  elm: 'i-ion-file-type-elm',
  erlang: 'i-ion-file-type-erlang',
  eslint: 'i-ion-file-type-eslint',
  exe: 'i-ion-file-type-exe',
  file: 'i-ion-file-type-file',
  firebase: 'i-ion-file-type-firebase',
  git: 'i-ion-file-type-git',
  gitlab: 'i-ion-file-type-gitlab',
  go: 'i-ion-file-type-go',
  gradle: 'i-ion-file-type-gradle',
  graphql: 'i-ion-file-type-graphql',
  haskell: 'i-ion-file-type-haskell',
  haxe: 'i-ion-file-type-haxe',
  helm: 'i-ion-file-type-helm',
  html: 'i-ion-file-type-html',
  image: 'i-ion-file-type-image',
  java: 'i-ion-file-type-java',
  javascript: 'i-ion-file-type-javascript',
  jinja: 'i-ion-file-type-jinja',
  json: 'i-ion-file-type-json',
  julia: 'i-ion-file-type-julia',
  kotlin: 'i-ion-file-type-kotlin',
  kubernetes: 'i-ion-file-type-kubernetes',
  lock: 'i-ion-file-type-lock',
  lua: 'i-ion-file-type-lua',
  makefile: 'i-ion-file-type-makefile',
  markdown: 'i-ion-file-type-markdown',
  nest: 'i-ion-file-type-nest',
  next: 'i-ion-file-type-next',
  nginx: 'i-ion-file-type-nginx',
  nix: 'i-ion-file-type-nix',
  nodejs: 'i-ion-file-type-nodejs',
  npm: 'i-ion-file-type-npm',
  nuxt: 'i-ion-file-type-nuxt',
  ocaml: 'i-ion-file-type-ocaml',
  pdf: 'i-ion-file-type-pdf',
  perl: 'i-ion-file-type-perl',
  php: 'i-ion-file-type-php',
  pnpm: 'i-ion-file-type-pnpm',
  powershell: 'i-ion-file-type-powershell',
  prettier: 'i-ion-file-type-prettier',
  prisma: 'i-ion-file-type-prisma',
  proto: 'i-ion-file-type-proto',
  pug: 'i-ion-file-type-pug',
  python: 'i-ion-file-type-python',
  react: 'i-ion-file-type-react',
  readme: 'i-ion-file-type-readme',
  rollup: 'i-ion-file-type-rollup',
  ruby: 'i-ion-file-type-ruby',
  rust: 'i-ion-file-type-rust',
  sass: 'i-ion-file-type-sass',
  scala: 'i-ion-file-type-scala',
  settings: 'i-ion-file-type-settings',
  solidity: 'i-ion-file-type-solidity',
  storybook: 'i-ion-file-type-storybook',
  stylelint: 'i-ion-file-type-stylelint',
  supabase: 'i-ion-file-type-supabase',
  svelte: 'i-ion-file-type-svelte',
  svg: 'i-ion-file-type-svg',
  swift: 'i-ion-file-type-swift',
  tailwindcss: 'i-ion-file-type-tailwindcss',
  terraform: 'i-ion-file-type-terraform',
  tex: 'i-ion-file-type-tex',
  turborepo: 'i-ion-file-type-turborepo',
  typescript: 'i-ion-file-type-typescript',
  video: 'i-ion-file-type-video',
  vite: 'i-ion-file-type-vite',
  vitest: 'i-ion-file-type-vitest',
  vue: 'i-ion-file-type-vue',
  webassembly: 'i-ion-file-type-webassembly',
  webpack: 'i-ion-file-type-webpack',
  xaml: 'i-ion-file-type-xaml',
  xml: 'i-ion-file-type-xml',
  yaml: 'i-ion-file-type-yaml',
  yarn: 'i-ion-file-type-yarn',
  zig: 'i-ion-file-type-zig',
  zip: 'i-ion-file-type-zip',
} as const

type FileTypeIconName = keyof typeof FILE_TYPE_ICONS

export function FileTypeIcon({
  path,
  className,
}: {
  path: string
  className?: string
}) {
  const name = fileTypeIconName(path)
  return (
    <span
      aria-hidden="true"
      className={`inline-grid size-4 shrink-0 place-items-center ${className ?? ''}`}
    >
      <span className={FILE_TYPE_ICONS[name]} style={{ width: '100%', height: '100%' }} />
    </span>
  )
}

function fileTypeIconName(path: string): FileTypeIconName {
  const name = path.split(/[\\/]/).at(-1)?.toLocaleLowerCase() ?? path.toLocaleLowerCase()
  if (name.startsWith('readme')) return 'readme'
  if (/^(license|licence|copying)/.test(name)) return 'certificate'
  if (name.startsWith('dockerfile') || name.startsWith('compose.')) return 'docker'
  if (name === 'cmakelists.txt' || name.startsWith('cmake.')) return 'cmake'
  if (name === 'makefile' || name.startsWith('makefile.') || name === 'justfile') return 'makefile'
  if (['cargo.toml', 'cargo.lock', 'rust-toolchain.toml'].includes(name)) return 'rust'
  if (['go.mod', 'go.sum', 'go.work'].includes(name)) return 'go'
  if (name === 'pyproject.toml' || name === 'pipfile' || name.startsWith('requirements')) return 'python'
  if (['bun.lock', 'bun.lockb', 'bunfig.toml'].includes(name)) return 'bun'
  if (name.startsWith('pnpm-') || name === '.pnpmfile.cjs') return 'pnpm'
  if (name === 'yarn.lock' || name.startsWith('.yarnrc')) return 'yarn'
  if (name === 'package.json') return 'nodejs'
  if (name === 'package-lock.json') return 'npm'
  if (name === 'tsconfig.json' || name.startsWith('tsconfig.')) return 'typescript'
  if (name === 'jsconfig.json' || name.startsWith('jsconfig.')) return 'javascript'
  if (['.gitignore', '.gitattributes', '.gitmodules', '.gitconfig'].includes(name)) return 'git'
  if (name === '.editorconfig') return 'editorconfig'
  if (name.startsWith('.env')) return 'settings'
  if (name.startsWith('.prettier') || name.startsWith('prettier.config.')) return 'prettier'
  if (name.startsWith('.eslint') || name.startsWith('eslint.config.')) return 'eslint'
  if (name.startsWith('biome.json')) return 'biome'
  if (name.startsWith('.babel') || name.startsWith('babel.config.')) return 'babel'
  if (name.startsWith('.stylelint') || name.startsWith('stylelint.config.')) return 'stylelint'
  if (name.startsWith('vite.config.')) return 'vite'
  if (name.startsWith('vitest.config.') || name.startsWith('vitest.workspace.')) return 'vitest'
  if (name.startsWith('webpack.')) return 'webpack'
  if (name.startsWith('rollup.config.')) return 'rollup'
  if (name.startsWith('next.config.') || name === 'next-env.d.ts') return 'next'
  if (name.startsWith('nuxt.config.') || name === '.nuxtrc') return 'nuxt'
  if (name.startsWith('astro.config.')) return 'astro'
  if (name === 'angular.json' || name.endsWith('.component.ts')) return 'angular'
  if (name === 'nest-cli.json') return 'nest'
  if (name.startsWith('tailwind.config.')) return 'tailwindcss'
  if (name.startsWith('svelte.config.')) return 'svelte'
  if (name.startsWith('vue.config.')) return 'vue'
  if (name === 'firebase.json' || name === '.firebaserc') return 'firebase'
  if (name === 'supabase.toml') return 'supabase'
  if (name.startsWith('prisma.config.')) return 'prisma'
  if (name === 'turbo.json') return 'turborepo'
  if (name.startsWith('deno.json') || name === 'deno.lock') return 'deno'
  if (name === '.gitlab-ci.yml' || name === '.gitlab-ci.yaml') return 'gitlab'
  if (name === 'kustomization.yaml' || name === 'kustomization.yml') return 'kubernetes'
  if (name === 'chart.yaml' || name === 'values.yaml') return 'helm'
  if (name === 'nginx.conf') return 'nginx'
  if (name === '.nvmrc' || name === '.node-version') return 'nodejs'
  if (['build.gradle', 'settings.gradle', 'gradlew', 'gradlew.bat'].includes(name)) return 'gradle'
  if (name.includes('.stories.') || name.includes('.story.')) return 'storybook'
  if (name === 'gemfile' || name === 'gemfile.lock') return 'ruby'
  if (name === 'pom.xml') return 'java'

  const extension = name.includes('.') ? name.split('.').at(-1) ?? '' : ''
  if (extension === 'rs') return 'rust'
  if (['js', 'mjs', 'cjs'].includes(extension)) return 'javascript'
  if (['ts', 'mts', 'cts'].includes(extension)) return 'typescript'
  if (['jsx', 'tsx'].includes(extension)) return 'react'
  if (['py', 'pyi', 'pyw'].includes(extension)) return 'python'
  if (extension === 'go') return 'go'
  if (['c', 'h', 'm'].includes(extension)) return 'c'
  if (['cc', 'cpp', 'cxx', 'hh', 'hpp', 'hxx', 'mm'].includes(extension)) return 'cpp'
  if (extension === 'cs') return 'csharp'
  if (extension === 'swift') return 'swift'
  if (['kt', 'kts'].includes(extension)) return 'kotlin'
  if (['java', 'class'].includes(extension)) return 'java'
  if (extension === 'rb') return 'ruby'
  if (extension === 'php') return 'php'
  if (['html', 'htm'].includes(extension)) return 'html'
  if (['css', 'less'].includes(extension)) return 'css'
  if (['scss', 'sass'].includes(extension)) return 'sass'
  if (['json', 'jsonc', 'jsonl'].includes(extension)) return 'json'
  if (['yaml', 'yml'].includes(extension)) return 'yaml'
  if (['toml', 'ini', 'cfg', 'conf', 'config'].includes(extension)) return 'settings'
  if (['xml', 'xsl', 'plist'].includes(extension)) return 'xml'
  if (['md', 'mdx', 'markdown'].includes(extension)) return 'markdown'
  if (['sh', 'bash', 'zsh', 'fish'].includes(extension)) return 'console'
  if (['ps1', 'psm1'].includes(extension)) return 'powershell'
  if (['sql', 'db', 'sqlite', 'sqlite3', 'csv', 'xls', 'xlsx'].includes(extension)) return 'database'
  if (['png', 'jpg', 'jpeg', 'gif', 'webp', 'avif', 'ico', 'tiff'].includes(extension)) return 'image'
  if (extension === 'svg') return 'svg'
  if (extension === 'pdf') return 'pdf'
  if (['mp3', 'wav', 'flac', 'ogg', 'm4a'].includes(extension)) return 'audio'
  if (['mp4', 'mov', 'avi', 'webm', 'mkv'].includes(extension)) return 'video'
  if (['zip', 'gz', 'tgz', 'bz2', 'xz', '7z', 'rar', 'tar', 'jar'].includes(extension)) return 'zip'
  if (['wasm', 'wat'].includes(extension)) return 'webassembly'
  if (['svelte', 'vue', 'lua', 'dart', 'astro', 'prisma', 'xaml', 'zig', 'nix', 'proto'].includes(extension)) return extension as FileTypeIconName
  if (['tf', 'tfvars'].includes(extension)) return 'terraform'
  if (['graphql', 'gql'].includes(extension)) return 'graphql'
  if (['coffee', 'cson'].includes(extension)) return 'coffee'
  if (extension === 'cr') return 'crystal'
  if (['ex', 'exs'].includes(extension)) return 'elixir'
  if (extension === 'elm') return 'elm'
  if (['erl', 'hrl'].includes(extension)) return 'erlang'
  if (['clj', 'cljs', 'cljc', 'edn'].includes(extension)) return 'clojure'
  if (['hs', 'lhs'].includes(extension)) return 'haskell'
  if (['hx', 'hxml'].includes(extension)) return 'haxe'
  if (['jinja', 'jinja2', 'j2'].includes(extension)) return 'jinja'
  if (extension === 'jl') return 'julia'
  if (['ml', 'mli'].includes(extension)) return 'ocaml'
  if (['pl', 'pm'].includes(extension)) return 'perl'
  if (['pug', 'jade'].includes(extension)) return 'pug'
  if (['scala', 'sbt', 'sc'].includes(extension)) return 'scala'
  if (extension === 'sol') return 'solidity'
  if (['tex', 'sty', 'cls'].includes(extension)) return 'tex'
  if (['diff', 'patch'].includes(extension)) return 'diff'
  if (['exe', 'dll', 'so', 'dylib'].includes(extension)) return 'exe'
  if (extension === 'lock') return 'lock'
  return 'file'
}

const PROVIDER_ICONS: Record<ProviderKind, string> = {
  antigravity: 'i-lucide-sparkles',
  amp: 'i-ion-provider-amp',
  claude: 'i-ion-provider-claude',
  codex: 'i-ion-provider-openai',
  cursor: 'i-ion-provider-cursor',
  deepSeek: 'i-ion-provider-deepseek',
  fx: 'i-ion-provider-fx',
  openCode: 'i-ion-provider-opencode',
  openCode2: 'i-ion-provider-opencode2',
  grok: 'i-ion-provider-grok',
  kimi: 'i-ion-provider-kimi',
  nebius: 'i-lucide-zap',
  ohMyPi: 'i-ion-provider-ohmypi',
  pi: 'i-ion-provider-pi',
}

export const PROVIDERS: Array<{
  id: ProviderKind
  name: string
  shortName: string
  command: string
}> = [
  { id: 'amp', name: 'Amp', shortName: 'Amp', command: 'amp' },
  { id: 'claude', name: 'Claude Code', shortName: 'Claude', command: 'claude' },
  { id: 'codex', name: 'Codex CLI', shortName: 'Codex', command: 'codex' },
  { id: 'cursor', name: 'Cursor CLI', shortName: 'Cursor', command: 'cursor-agent' },
  { id: 'deepSeek', name: 'DeepSeek Harness', shortName: 'DeepSeek', command: 'dsh' },
  { id: 'fx', name: 'Fx', shortName: 'Fx', command: 'fx' },
  { id: 'openCode', name: 'OpenCode', shortName: 'OpenCode', command: 'opencode' },
  { id: 'openCode2', name: 'OpenCode 2', shortName: 'OpenCode 2', command: 'opencode2' },
  { id: 'grok', name: 'Grok Build', shortName: 'Grok', command: 'grok' },
  { id: 'kimi', name: 'Kimi Code', shortName: 'Kimi', command: 'kimi' },
  { id: 'nebius', name: 'Ion Agent', shortName: 'Ion Agent', command: 'nebius-native' },
  { id: 'ohMyPi', name: 'Oh My Pi', shortName: 'Oh My Pi', command: 'omp' },
  { id: 'pi', name: 'Pi', shortName: 'Pi', command: 'pi' },
  { id: 'antigravity', name: 'Antigravity', shortName: 'Antigravity', command: 'agy' },
]

export function providerMeta(provider: ProviderKind) {
  return PROVIDERS.find((candidate) => candidate.id === provider) ?? PROVIDERS[2]!
}

export function ProviderIcon({
  provider,
  className,
  label,
}: {
  provider: ProviderKind
  className?: string
  label?: string
}) {
  return (
    <span
      aria-hidden={label ? undefined : true}
      aria-label={label}
      className={`inline-grid size-4 shrink-0 place-items-center ${providerColor(provider)} ${className ?? ''}`}
      role={label ? 'img' : undefined}
    >
      <span
        aria-hidden="true"
        className={PROVIDER_ICONS[provider]}
        style={{ width: '100%', height: '100%' }}
      />
    </span>
  )
}

function providerColor(provider: ProviderKind) {
  if (provider === 'amp') return 'text-[#f34e3f]'
  if (provider === 'claude') return 'text-[#d97757]'
  if (provider === 'deepSeek') return 'text-[#4d6bfe]'
  return 'text-[#34363b] dark:text-[#f3f3f3]'
}
