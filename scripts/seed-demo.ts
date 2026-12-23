#!/usr/bin/env bun
//
// Fill a separate development copy of Ion with made-up work, for the pictures
// on the website and for trying pages that need content. It never touches the
// real data: the folder must be a demo folder that a development build created.
//
//   ION_DEBUG_DATA=<folder> target/debug/waku     # once, then close it
//   bun scripts/seed-demo.ts <folder>
//   ION_DEBUG_DATA=<folder> target/debug/waku
import { Database } from "bun:sqlite";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve, sep } from "node:path";

const root = resolve(import.meta.dir, "..");
const folder = resolve(process.argv[2] ?? "");
if (!folder.startsWith(join(root, "target") + sep) || !existsSync(join(folder, "app.db"))) {
  throw new Error("Give a folder under target/ that a development build has already opened.");
}

/** The same name always gets the same id, so running this twice changes nothing. */
const id = (name: string) => {
  const hex = createHash("sha256").update(`ion-demo:${name}`).digest("hex");
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-4${hex.slice(13, 16)}-a${hex.slice(17, 20)}-${hex.slice(20, 32)}`;
};
const now = Math.floor(Date.now() / 1000);
const minutes = (count: number) => now - count * 60;

// ---------------------------------------------------------------- projects

const projects = [
  { key: "trailhead", name: "trailhead" },
  { key: "trailhead-site", name: "trailhead-site" },
  { key: "field-notes", name: "field-notes" },
].map((project, position) => ({
  ...project,
  id: id(`project:${project.key}`),
  path: join(folder, "..", "projects", project.key),
  position,
}));
const trailhead = projects[0]!;
for (const project of projects) {
  mkdirSync(join(project.path, "src"), { recursive: true });
  writeFileSync(join(project.path, "README.md"), `# ${project.name}\n`);
  if (!existsSync(join(project.path, ".git"))) {
    const git = (...args: string[]) =>
      Bun.spawnSync(["git", "-c", "user.name=Demo", "-c", "user.email=demo@example.com", ...args], { cwd: project.path });
    git("init", "-q", "-b", "main");
    git("add", "-A");
    git("commit", "-q", "-m", "Start");
  }
}

// ----------------------------------------------------- agents, team, loops

const agent = (name: string, expertise: string, provider: string, instructions: string, access: object = {}) => ({
  kind: "agent",
  id: id(`agent:${name}`),
  name,
  expertise,
  instructions,
  provider,
  model: null,
  expectedOutput: "What changed, how it was checked, and anything still open.",
  execution: { environment: "local", sandboxTarget: null, localFallback: true },
  access: { workspaceRead: true, workspaceWrite: false, shell: false, network: false, appActions: [], ...access },
  maxParallelTasks: 1,
});
const writes = { workspaceWrite: true, shell: true };
const agents = [
  agent("Planner", "Planning and review", "codex", "Split the goal into small tasks and check every result before accepting it."),
  agent("Builder", "Implementation", "claude", "Make the smallest change that fully does the job, and add tests for it.", writes),
  agent("Tester", "Quality", "codex", "Try to break it. Report only what you can show.", writes),
  agent("Designer", "Interface and words", "claude", "Follow the design rules in DESIGN.md. Offer choices as pictures.", writes),
  agent("Researcher", "Finding things out", "openCode", "Find primary sources and say how sure you are.", { network: true }),
];
const by = (name: string) => id(`agent:${name}`);
const team = {
  kind: "team",
  id: id("team:trail-crew"),
  name: "Trail crew",
  objective: "Plan, build and check one feature at a time.",
  members: [
    { agentId: by("Planner"), parentId: null },
    ...["Builder", "Tester", "Designer", "Researcher"].map((name) => ({ agentId: by(name), parentId: by("Planner") })),
  ],
};
const goTo = (index: number) => ({ type: "stage", index });
const stage = (title: string, action: object, instructions: string, more: object = {}) => ({
  action,
  title,
  instructions,
  requiresDecision: false,
  teamId: null,
  ...more,
});
const back = (next: object, rounds: number, first = 0) => ({
  maxRounds: rounds,
  transition: { type: "onResult", onPass: next, onFail: goTo(first) },
});
const finish = { type: "finish" };
const check = (...argv: string[]) => ({ type: "check", commands: [{ argv, timeoutSeconds: 600 }] });
const does = (name: string) => ({ type: "agent", agentId: by(name) });
const loop = (name: string, prompt: string, stages: object[]) => ({
  kind: "workflow",
  id: id(`loop:${name}`),
  name,
  projectId: trailhead.id,
  prompt,
  stages,
  limits: null,
});
const loops = [
  loop("Build a feature", "Save maps for offline use, with tests.", [
    stage("Build", does("Builder"), "Build the feature. If work came back, fix exactly what was reported."),
    stage("Check", check("bun", "test"), "Run the tests.", back(goTo(2), 4)),
    stage("Review", does("Tester"), "Pass it only if you would merge it.", back(goTo(3), 3)),
    stage("Approve", does("Planner"), "Write the summary a person reads before merging.", { requiresDecision: true }),
  ]),
  loop("Design a screen", "Design the download screen for offline maps.", [
    stage(
      "Two versions",
      {
        type: "together",
        branches: [
          { agentId: by("Designer"), instructions: "A calm, map-first version." },
          { agentId: by("Builder"), instructions: "A dense version for people with many trails." },
        ],
      },
      "Each agent makes its own version.",
    ),
    stage("Compare", does("Planner"), "Compare both with the design rules and pick one.", { requiresDecision: true }),
    stage("Build", does("Builder"), "Build the chosen version."),
    stage("Check", check("bun", "test"), "Run the tests.", back(finish, 3, 2)),
  ]),
  loop("Fix a bug", "Find the cause first, then fix it.", [
    stage("Reproduce", does("Tester"), "Write a failing test."),
    stage("Fix", does("Builder"), "Fix the cause, not the symptom."),
    stage("Check", check("bun", "test"), "Run the tests.", back(finish, 4, 1)),
  ]),
];

// ------------------------------------------------------------------- board

const offline = id("goal:offline");
const polish = id("goal:polish");
type Row = [number, string, string, string | null, string | null, string, number, string | null];
const board: Row[] = [
  [12, "Save maps for offline use", "working", "Builder", offline, "Keep a trail usable without a signal.", 6, null],
  [13, "Test the empty states", "working", "Tester", polish, "First launch, no trails, no signal.", 14, null],
  [9, "Choose the export format", "blocked", "Designer", offline, "People want to take a trail with them.", 21, "GPX keeps every point; PDF is easier to print. Which one first?"],
  [11, "Speed up trail search", "review", "Builder", polish, "Search feels slow with many trails.", 32, "Search now answers in 40 ms, down from 610 ms. 212 tests pass."],
  [10, "Design the download screen", "review", "Designer", offline, "Show size and progress.", 55, "Two versions are ready. I recommend the map-first one."],
  [14, "Remember the last trail", "ready", "Builder", polish, "Open where people left off.", 60, null],
  [15, "Shrink the map download", "ready", "Builder", offline, "Most trails need three zoom levels.", 70, null],
  [16, "Share a trail with friends", "backlog", null, null, "A link that opens the trail.", 90, null],
  [17, "Compare tile providers", "backlog", "Researcher", offline, "Price, limits and offline rights.", 95, null],
  [7, "Sign in with a passkey", "done", "Builder", null, "", 300, "Passkeys work on every platform we support."],
  [8, "Dark maps", "done", "Designer", polish, "", 420, "Contrast is at least 4.5 to 1 everywhere."],
];

// ----------------------------------------------------------- conversations

type Activity = { kind: string; title: string; detail?: string; output?: string; args?: object };
type Talk = { key: string; title: string; provider: string; project: string; age: number; turns: Array<{ ask: string; work?: Activity[]; answer: string; files?: Array<[string, number, number]> }> };
const talks: Talk[] = [
  {
    key: "search",
    title: "Speed up trail search",
    provider: "claude",
    project: "trailhead",
    age: 4,
    turns: [
      {
        ask: "Search feels slow once someone has a few hundred trails. Find out why, fix it, and show me the numbers.",
        work: [
          { kind: "search", title: "grep", detail: '{"query":"searchTrails"}', output: "src/search.ts:14: export function searchTrails(query: string) {" },
          { kind: "command", title: "bash", detail: '{"command":"bun bench search"}', output: "search over 800 trails   610 ms" },
          { kind: "fileChange", title: "edit", detail: "+48 −17", args: { filePath: "src/search.ts" }, output: "@@ -14,9 +14,22 @@\n-  return trails.filter((trail) => normalize(trail.name).includes(needle));\n+  return index.lookup(needle);" },
          { kind: "command", title: "bash", detail: '{"command":"bun test"}', output: "212 pass\n0 fail" },
        ],
        answer:
          "Search now answers in **40 ms** instead of 610 ms with 800 trails.\n\nEvery key press normalized every trail name again. The names are now normalized once into a small index, which updates when a trail changes.\n\n| Trails | Before | Now |\n| --- | --- | --- |\n| 100 | 82 ms | 9 ms |\n| 800 | 610 ms | 40 ms |\n| 5,000 | 3.9 s | 95 ms |\n\nAll 212 tests pass, including four new ones for renamed and deleted trails.",
        files: [["src/search.ts", 48, 17], ["src/search-index.ts", 61, 0], ["test/search.test.ts", 74, 3]],
      },
    ],
  },
  { key: "offline", title: "Save maps for offline use", provider: "claude", project: "trailhead", age: 6, turns: [{ ask: "Keep a trail usable without a signal.", answer: "I'm storing the tiles around each saved trail. Next I'll add a size limit." }] },
  { key: "empty", title: "Test the empty states", provider: "codex", project: "trailhead", age: 14, turns: [{ ask: "Check first launch, no trails and no signal.", answer: "First launch and no trails read well. Without a signal the map stays blank and says nothing; I'm writing a test for it." }] },
  { key: "headline", title: "Write a shorter headline", provider: "codex", project: "trailhead-site", age: 48, turns: [{ ask: "The headline is too long.", answer: "**Know the way, even without a signal.** Seven words, and it names the reason people install it." }] },
  { key: "bear", title: "Summarize the bear safety notes", provider: "openCode", project: "field-notes", age: 180, turns: [{ ask: "One page, for beginners.", answer: "Done. It fits one page and links to the park's own rules." }] },
];

// ------------------------------------------------------------------- write

const app = new Database(join(folder, "app.db"));
app.run("PRAGMA busy_timeout = 10000");
app.transaction(() => {
  for (const table of ["messages", "session_details", "sessions", "projects"]) app.run(`DELETE FROM ${table}`);
  for (const project of projects) {
    app.run("INSERT INTO projects(id, name, path, position, created_at) VALUES (?, ?, ?, ?, ?)", [project.id, project.name, resolve(project.path), project.position, minutes(9000)]);
  }
  for (const talk of talks) {
    const session = id(`talk:${talk.key}`);
    const project = projects.find((candidate) => candidate.key === talk.project)!.id;
    const started = minutes(talk.age + 9);
    const updated = minutes(talk.age);
    const turns: object[] = [];
    const blocks: object[] = [];
    let position = 0;
    const say = (turn: string, role: string, content: string, at: number) =>
      app.run("INSERT INTO messages(id, session_id, turn_id, position, role, content, created_at, streaming) VALUES (?, ?, ?, ?, ?, ?, ?, 0)", [id(`${talk.key}:${position}`), session, turn, position++, role, content, at]);
    app.run("INSERT INTO sessions(id, project_id, title, provider, model, status, created_at, updated_at, last_reply_at) VALUES (?, ?, ?, ?, NULL, 'idle', ?, ?, ?)", [session, project, talk.title, talk.provider, started, updated, updated]);
    talk.turns.forEach((turn, index) => {
      const turnId = id(`${talk.key}:turn:${index}`);
      say(turnId, "user", turn.ask, started);
      if (turn.work) {
        blocks.push({
          after_message: position,
          turn_id: turnId,
          content: {
            kind: "activities",
            data: turn.work.map((work, step) => ({
              id: id(`${talk.key}:work:${index}:${step}`),
              source_id: `call_${step}`,
              kind: work.kind,
              title: work.title,
              detail: work.detail ?? null,
              arguments: JSON.stringify(work.args ?? JSON.parse(work.detail ?? "{}"), null, 2),
              output: work.output,
              failed: false,
              complete: true,
            })),
          },
        });
      }
      say(turnId, "assistant", turn.answer, updated);
      turns.push({
        id: turnId,
        turn_count: index + 1,
        status: "completed",
        provider_turn_started: true,
        started_at: started,
        completed_at: updated,
        checkpoint: turn.files
          ? {
              turn_count: index + 1,
              git_ref: `refs/waku/session-${session}-turn-${index + 1}`,
              status: "ready",
              additions: turn.files.reduce((sum, [, additions]) => sum + additions, 0),
              deletions: turn.files.reduce((sum, [, , deletions]) => sum + deletions, 0),
              files: turn.files.map(([path, additions, deletions]) => ({ path, additions, deletions })),
              created_at: updated,
            }
          : null,
      });
    });
    app.run("INSERT INTO session_details(session_id, data) VALUES (?, ?)", [
      session,
      JSON.stringify({ id: session, title: talk.title, project_id: project, provider: talk.provider, model: null, runtime_mode: "fullAccess", status: "idle", created_at: started, updated_at: updated, last_reply_at: updated, provider_cursor: null, turns, transcript_blocks: blocks }),
    ]);
  }
})();
app.close();

const control = new Database(join(folder, "ion-control.db"));
control.run("PRAGMA busy_timeout = 10000");
control.transaction(() => {
  for (const table of ["ion_control_records", "ion_board_tasks", "ion_goals"]) control.run(`DELETE FROM ${table}`);
  for (const record of [...agents, team, ...loops]) {
    control.run("INSERT INTO ion_control_records(id, kind, body) VALUES (?, ?, ?)", [record.id, record.kind, JSON.stringify(record)]);
  }
  control.run("UPDATE ion_control_revision SET revision = revision + 1");
  for (const [goal, title, detail] of [
    [offline, "Trails work without a signal", "Maps, search and notes all work offline."],
    [polish, "Feels fast and finished", "Nothing blank, nothing slow."],
  ] as const) {
    control.run("INSERT INTO ion_goals(id, project_id, title, detail, done, created_at) VALUES (?, ?, ?, ?, 0, ?)", [goal, trailhead.id, title, detail, minutes(4000)]);
  }
  for (const [number, title, state, owner, goal, detail, age, note] of board) {
    control.run(
      "INSERT INTO ion_board_tasks(id, number, project_id, goal_id, parent_id, title, detail, state, owner, thread, note, feedback, claim, revision, created_at, updated_at) VALUES (?, ?, ?, ?, NULL, ?, ?, ?, ?, NULL, ?, NULL, NULL, 1, ?, ?)",
      [id(`task:${number}`), number, trailhead.id, goal, title, detail, state, owner ? by(owner) : null, note, minutes(age + 600), minutes(age)],
    );
  }
  // Nobody starts by themselves: this copy is for looking, not for working.
  for (const { id: agentId } of agents) control.run("INSERT OR IGNORE INTO ion_paused_agents(agent_id) VALUES (?)", [agentId]);
})();
control.close();

const statePath = join(folder, "state.json");
const state = JSON.parse(readFileSync(statePath, "utf8"));
writeFileSync(statePath, JSON.stringify({ ...state, selected_project: trailhead.id, selected_session: null }, null, 2));
const settingsPath = join(folder, "daemon-settings.json");
const settings = existsSync(settingsPath) ? JSON.parse(readFileSync(settingsPath, "utf8")) : {};
writeFileSync(settingsPath, JSON.stringify({ ...settings, ion_onboarding: { version: 1, step: "gateway", dismissed: true } }, null, 2));
console.log(`Filled ${folder}: ${projects.length} projects, ${talks.length} conversations, ${board.length} board tasks, ${agents.length} agents, ${loops.length} loops.`);
