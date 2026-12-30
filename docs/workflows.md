# Workflows and loops

A workflow is a saved list of stages for one project. A stage is done by one of
four things:

| Done by | What happens | How it passes |
| --- | --- | --- |
| One agent | A saved agent works with its own harness, tools, skills and connected servers | It finishes; or, on a pass/fail route, it ends with `VERDICT: PASS` |
| Several agents side by side | Two to six agents each do their own part at the same time | All of them finish and their changes fit together |
| Commands | Ion runs exact commands on the computer the loop runs on | Every command exits with 0 |
| A team | A lead delegates and reviews through Ion's own tools | Its report meets the stage's document requirements |

## A loop that ends when the work is right

1. **Build**, done by an agent that may write files and run commands.
2. **Check**, done by commands such as `npm run lint && npm test`. Route: repeat
   until it passes, on fail go to stage 1.
3. **Review**, done by a different agent, ideally on another model. Route:
   repeat until it passes, on fail go to stage 1.
4. **Ship**, with your approval before it starts.

A failed check or review sends its evidence back to the agent that fixes it.
Every pass through the loop is kept in the run's history.

## Ready-made loops

Loops → templates has eight to start from: a feature, a bug fix, tests, a code
review, a design, research, an AI model change and media work. Opening one fills
in the editor; nothing is saved or run until you save it.

You can also describe what you want and let any installed agent draft it. The
draft uses that agent's own plan or model, and opens in the editor like a
template does.

## Loops as files

**Save to project file** writes a workflow to `.ion/workflows/<name>.json` in its
project. Commit it, and everyone who opens the project in Ion can use it from the
templates page. A file names its agents; Ion matches them to yours by name.

- A file never contains an account, a key or a connected app.
- Opening a file only fills in the editor. Its commands still need your approval
  before they run, like any other.
- `{test}` and `{build}` in a template's commands are replaced by the project's
  own commands.

## Agents side by side

Use this when the parts touch different files, such as an API and its page.

- Each agent gets its own copy of the run's files, including earlier steps' work,
  and is told what the others are doing.
- Ion joins the changes when every agent has finished. Different edits to one file
  are fine.
- If two agents changed the same lines, or one of them failed, nothing is joined.
  The run asks you, and all the work stays in the agents' own tasks.
- The stage has no pass or fail route. Follow it with a check or a review.
- Joining needs Git 2.38 or newer.

## Insights: how a loop is doing

Every workflow has **Insights**, on the desktop and the phone. After a few runs
you see how many finished, how long a typical run takes and how much of that was
waiting for you, the tokens used, and for each step how often it failed.

After three finished runs Ion also gives one suggestion, about the step that
costs the most. *Review the change* opens the editor with the change already
made; nothing is saved until you save it. From then on the numbers are about the
runs since your change, and Ion shows whether it helped: how many runs went
through without a failed step, before and after.

The numbers come from the last 50 runs on this computer. Agents that do not
report tokens are shown as not reported.

## On the phone

Work → Workflows & routines lists your workflows, routines and their runs. Press
play to start one, and open a run to follow its steps or answer its questions.
**+** offers the same ready-made loops, or an empty workflow. You can change a
step's agent or team, its instructions, and whether it repeats until it passes.
Commands and agents side by side are set up on the computer.

## Rules

- **Every loop has a limit.** At the limit the run waits: allow one more round,
  or stop. Limits, budgets and the run's deadline always apply.
- **Commands need your approval once per project.** Ion shows the exact command
  first. A changed command is a new command and asks again. Commands run with
  your permissions, in the run's worktree.
- **Commands are not shell scripts.** `&&` runs them in order. Pipes, redirects
  and variables are refused; put them in a script and run the script.
- **A crash is not a verdict.** If an agent stops early, is not signed in, or
  gives no verdict, the run waits for you instead of going round the loop.
- **Ion does not repeat an interrupted agent by itself**, because it may already
  have changed files. After a restart it asks first.

## Where the work happens

Agent and command stages share one Git worktree, made for the run, so your own
checkout stays untouched. Agents side by side work in copies of it. The project must be a Git repository. Each agent stage
is an ordinary task: open it to watch, answer its questions or continue it.
Review and merge the worktree as you would any other task's.

An agent's saved access decides how freely it works:

| Access | Mode |
| --- | --- |
| Read | Asks before anything else |
| Read and write | Edits without asking |
| Read, write and commands | The harness's automatic mode |
| Read, write, commands and network | Full access |

Team stages keep their own isolated, receipted workspaces. They receive the
previous stage's result as text, not the run's worktree.
