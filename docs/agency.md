# The agency

Tell Ion an idea. A crew of agents finds out who needs it, designs it, builds
it, tests it, puts it online, brings people to it and looks after it. They run
on your computer with your own sign-ins; Ion needs no account of its own.

## Start one

Open **Agency**, describe the product in a sentence or two, and choose:

- **Where it is now.** An idea starts at the beginning. A product that runs only
  for you starts with testing and launch. A product people use goes straight to
  upkeep.
- **The project.** A new one is made in `~/ion-projects`, or pick one you have.
  A folder without version history gets it, because agents need it to work
  safely side by side.
- **When it should ask you.** At every stage, only before something becomes
  public, costs money or is hard to undo, or for every result.

With two agents installed, such as Claude Code and Codex, one makes things and
the other tests them. A model misses its own mistakes more often than another's.

## Who works there

```text
Director
├── Product lead
├── Design lead
├── Engineering lead
│   ├── Tester
│   ├── Security
│   └── Operations
├── Marketing lead
│   ├── Writer
│   └── Support
└── Analyst
```

On the phone, **Work → Agency** shows the same: how far the product is, what waits
for you, and who does what.

Everyone hands their work to the one they report to. A lead looks at the files,
not only at the report, and accepts the work or sends it back with what to
change. After two rounds you decide.

Give the work to another PC or a server under **Works on**, for everyone at once or
in one person's form. It goes on there while this computer sleeps. See
[other computers](computers.md#let-agents-work-there).

Click someone who is working to watch or talk to them. Click someone who is free
to change their instructions, agent, model or access. The crew works for all
your products.

| Role | Starts with |
| --- | --- |
| Director, Product lead, Security | The strongest model |
| Leads, Tester, Operations, Analyst | A balanced model |
| Writer, Support | A fast model |

These are Claude's model families. Other agents start with the model Ion would
choose for a new chat with your account.

## How work moves

You decide how often Ion asks: at every stage, for every result, or only before it
matters. With the last one, even the Director's plan goes ahead by itself, and
Ion stops only at steps that are public, paid or hard to undo.

| Stage | Is over when |
| --- | --- |
| Idea | We know what to make, for whom and in which order |
| Design | It has a name, a look and screens to build from |
| Build | The first version runs |
| Check | It works for a stranger and is safe to open up |
| Launch | It is online and people have been told |
| Grow | The right people keep hearing about it |
| Care | It stays up, safe and better every week |

At the end of Idea the Director writes the plan, and its tasks fill the Build
stage. Once the product is live, weekly work repeats by itself: reading what
users say, posts, updates and backups, a report, and what to do next.
Every four weeks someone makes it faster and cheaper, and someone looks for new
security problems.

- Each task runs in its own copy of the project. Accepted work arrives as one
  merge on the branch you have open. If both changed the same lines, the agent
  brings them together; your folder is never left half done.
- What one finds out, the next one reads: everything is written into the
  `agency/` folder of the project.
- Anything public, paid or hard to undo waits for your yes, whatever you chose.
- Budgets, pauses and limits from the board apply here too.

## After launch

**Numbers, posts and feedback** on the Agency page shows whether the product is
up, what it earns, what people say and which posts are ready. Under **Connect
and follow** you decide what Ion looks at. It asks each service directly from
your computer; keys stay in the vault of your operating system.

- **Is it up.** Ion opens the address you give it every ten minutes.
- **Posts.** The writer saves drafts in `marketing/`. Nothing goes out without
  you: read a draft, then publish it. If the file changes after you read it, Ion
  asks you to read it again, and nothing is posted twice.
- **What people say.** Hacker News, Stack Overflow, App Store reviews and GitHub
  issues need no key. Bluesky is searched once you connect it. Ion looks every
  six hours.
- **Revenue.** Connect Stripe with a restricted key that may only read Balance.
  Ion refuses keys that can move money.

The crew gets the same facts: whoever writes the weekly report or answers users
starts from them.

| Channel | How a post gets there |
| --- | --- |
| Bluesky, Mastodon, Discord, Telegram, DEV | Ion posts it when you say so, with your own key |
| X, LinkedIn, Reddit, Hacker News, Product Hunt | Your browser opens with the text filled in |

A draft is a Markdown file that starts with where it goes:

```markdown
---
to: bluesky, linkedin
title: Maps without a signal
when: 2027-01-12
image: ../pictures/map.png
---

Maps now work where the signal does not.
```

## Make it yours

Add `.ion/agency.json` to a project to bring your own crew and plan. Start from
[the one that ships with Ion](../crates/waku-protocol/src/agency/blueprint.json).

| Role field | |
| --- | --- |
| `role`, `name` | A short key that tasks use, and what people see |
| `reportsTo` | Who reviews their work. Leads are listed before their people |
| `instructions`, `expertise`, `result` | How they work and what they hand in |
| `strength` | `strong`, `balanced` or `fast` |
| `may` | `write`, `commands`, `network` |

| Task field | |
| --- | --- |
| `key`, `stage`, `role`, `title`, `detail` | What is done, when and by whom |
| `after` | Tasks that have to be finished first |
| `careful` | Starts only with your yes |
| `plans` | Its answer lists the tasks of that stage |
| `everyDays` | Comes back after this many days once the product is live |
