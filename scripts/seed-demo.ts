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
import { existsSync, mkdirSync, readFileSync, rmSync, utimesSync, writeFileSync } from "node:fs";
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

// ------------------------------------------------------------------ assets

/** Height lines around a summit, the look of every picture in this demo. */
const hills = (width: number, height: number, line: string, cx = 0.62, cy = 0.45) =>
  Array.from({ length: 13 }, (_, ring) => {
    const points = Array.from({ length: 48 }, (_, step) => {
      const angle = (step / 48) * Math.PI * 2;
      const wobble = 1 + 0.16 * Math.sin(angle * 3 + ring * 0.35) + 0.09 * Math.cos(angle * 5 - ring * 0.2);
      const radius = (18 + ring * 30) * wobble;
      return `${(width * cx + Math.cos(angle) * radius * 1.35).toFixed(1)},${(height * cy + Math.sin(angle) * radius).toFixed(1)}`;
    });
    return `<polygon points="${points.join(" ")}" fill="none" stroke="${line}" stroke-width="1.6" opacity="${(0.95 - ring * 0.055).toFixed(2)}"/>`;
  }).join("");
const svg = (width: number, height: number, body: string) =>
  `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">${body}</svg>\n`;
const route = (color: string) =>
  `<path d="M90 380 C 170 320 190 250 280 262 S 420 330 470 230 S 590 120 700 150" fill="none" stroke="${color}" stroke-width="6" stroke-linecap="round" stroke-dasharray="2 13"/><circle cx="90" cy="380" r="9" fill="${color}"/><circle cx="700" cy="150" r="9" fill="${color}"/>`;
const phone = (x: number, paper: string, ink: string, accent: string, dense: boolean) => {
  const rows = dense ? 6 : 3;
  const height = dense ? 40 : 76;
  return `<g transform="translate(${x} 30)"><rect width="200" height="400" rx="26" fill="${paper}"/><rect x="16" y="24" width="168" height="${dense ? 70 : 130}" rx="12" fill="${accent}" opacity=".35"/>${Array.from({ length: rows }, (_, row) => {
    const y = (dense ? 108 : 170) + row * (height + 7);
    return `<rect x="16" y="${y}" width="168" height="${height}" rx="10" fill="${ink}" opacity=".08"/><rect x="28" y="${y + 13}" width="${96 - row * 8}" height="8" rx="4" fill="${ink}" opacity=".75"/><rect x="28" y="${y + height - 13}" width="${140 - row * 14}" height="4" rx="2" fill="${accent}"/>`;
  }).join("")}</g>`;
};
const pictures: Array<[string, string, string, number]> = [
  ["trailhead", "design/hero.svg", svg(800, 460, `<rect width="800" height="460" fill="#10241d"/>${hills(800, 460, "#7fd1a6")}${route("#c2ef68")}`), 5],
  ["trailhead", "design/download-calm.svg", svg(800, 460, `<rect width="800" height="460" fill="#e9f1e4"/>${phone(300, "#ffffff", "#16211a", "#4f8f5b", false)}`), 55],
  ["trailhead", "design/download-dense.svg", svg(800, 460, `<rect width="800" height="460" fill="#1a2430"/>${phone(300, "#243140", "#e8eef4", "#e8a04c", true)}`), 56],
  ["trailhead", "design/icon.svg", svg(480, 480, `<rect width="480" height="480" rx="108" fill="#c2ef68"/><path d="M96 348 206 156l60 104 38-60 80 148z" fill="#1b2510"/>`), 200],
  ["trailhead", "design/offline-poster.svg", svg(800, 460, `<rect width="800" height="460" fill="#f1ead9"/>${hills(800, 460, "#b9794a", 0.3, 0.6)}<text x="380" y="210" font-family="Georgia, serif" font-size="54" fill="#3b2a1c">No signal.</text><text x="380" y="272" font-family="Georgia, serif" font-size="54" fill="#3b2a1c">Still found.</text>`), 90],
  ["field-notes", "maps/bear-valley.svg", svg(800, 460, `<rect width="800" height="460" fill="#24331f"/>${hills(800, 460, "#d9c98a", 0.5, 0.5)}${route("#f2f0df")}`), 180],
];
const page = "<!doctype html><title>Trailhead</title><body style='font:18px system-ui;margin:12vmin;background:#10241d;color:#e8f3ec'><h1>Know the way, even without a signal.</h1><p>Save a trail once. Walk it anywhere.</p>";
const place = (project: string, path: string, content: string | Uint8Array, age: number) => {
  const file = join(projects.find((candidate) => candidate.key === project)!.path, path);
  mkdirSync(resolve(file, ".."), { recursive: true });
  writeFileSync(file, content);
  utimesSync(file, minutes(age), minutes(age));
};
for (const [project, path, content, age] of pictures) place(project, path, content, age);
place("trailhead-site", "index.html", page, 48);
place("trailhead", "models/summit-marker.gltf", JSON.stringify({ asset: { version: "2.0" }, scenes: [{ nodes: [] }], scene: 0 }), 320);
// A short clip and a sound, when ffmpeg is there to make them.
if (Bun.which("ffmpeg")) {
  const make = (project: string, path: string, age: number, ...input: string[]) => {
    const file = join(projects.find((candidate) => candidate.key === project)!.path, path);
    mkdirSync(resolve(file, ".."), { recursive: true });
    const made = Bun.spawnSync(["ffmpeg", "-v", "error", "-y", ...input, file]);
    if (made.success) utimesSync(file, minutes(age), minutes(age));
  };
  make("trailhead-site", "out/launch.mp4", 30, "-f", "lavfi", "-i", "gradients=s=960x540:c0=#10241d:c1=#c2ef68:duration=3:speed=0.02", "-pix_fmt", "yuv420p");
  make("trailhead-site", "out/launch-theme.mp3", 31, "-f", "lavfi", "-i", "sine=frequency=330:duration=2");
}

for (const project of projects) {
  for (const args of [["add", "-A"], ["-c", "user.name=Demo", "-c", "user.email=demo@example.com", "commit", "-q", "-m", "Add the pictures"]]) {
    Bun.spawnSync(["git", ...args], { cwd: project.path });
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

// ------------------------------------------------------------------ agency

/** One product that people use already, with the crew that ships with Ion. */
const blueprint = JSON.parse(readFileSync(join(root, "crates/waku-protocol/src/agency/blueprint.json"), "utf8")) as {
  roles: Array<{ role: string; name: string; reportsTo?: string; expertise: string; instructions: string; result: string; strength: string }>;
  tasks: Array<{ key: string; stage: string; role: string; title: string; detail: string; after?: string[]; careful?: boolean; everyDays?: number }>;
};
const product = projects[2]!;
const crew = blueprint.roles.map(({ role, reportsTo }) => ({
  role,
  agentId: id(`crew:${role}`),
  reportsTo: reportsTo ? id(`crew:${reportsTo}`) : null,
}));
const crewAgents = blueprint.roles.map((role) => ({
  kind: "agent",
  id: id(`crew:${role.role}`),
  name: role.name,
  expertise: role.expertise,
  instructions: role.instructions,
  expectedOutput: role.result,
  provider: ["tester", "security"].includes(role.role) ? "codex" : "claude",
  model: ["tester", "security"].includes(role.role) ? null : { strong: "opus", balanced: "sonnet", fast: "haiku" }[role.strength],
  maxParallelTasks: 2,
}));
const crewTeam = {
  kind: "team",
  id: id("crew"),
  name: "Agency",
  objective: "Take a product from an idea to launch, and look after it.",
  members: crew.map((member) => ({ agentId: member.agentId, parentId: member.reportsTo })),
};
const stages = ["idea", "design", "build", "check", "launch", "grow", "care"];
const built: typeof blueprint.tasks = [
  { key: "notes", stage: "build", role: "engineer", title: "Keep notes without a signal", detail: "" },
  { key: "sync", stage: "build", role: "engineer", title: "Bring notes together when back online", detail: "", after: ["notes"] },
  { key: "signin", stage: "build", role: "engineer", title: "Let people sign in", detail: "", after: ["notes"] },
  { key: "share", stage: "build", role: "engineer", title: "Share a notebook with a friend", detail: "", after: ["sync", "signin"] },
];
const plan = blueprint.tasks.flatMap((task) => (task.key === "build" ? built : [task]));
const planned = plan.map((task, index) => ({
  ...task,
  number: index + 1,
  id: id(`agency:${task.key}`),
  state: { upkeep: "working", listen: "working", posts: "working", next: "blocked" }[task.key] ?? (task.key === "report" ? "backlog" : "done"),
  note:
    task.key === "next"
      ? "People ask for two things most: exporting a notebook as a PDF, and sharing one with a friend. PDF takes about a day, sharing about a week. Which comes first?"
      : null,
}));
const agency = {
  projectId: product.id,
  idea: "A notebook for people who work outdoors. It has to work without a signal, take photos and places along with the text, and bring everything together once there is a connection.",
  autonomy: "everyStage",
  stage: "care",
  waiting: false,
  paused: false,
  teamId: crewTeam.id,
  crew,
  tasks: planned.map((task) => ({
    taskId: task.id,
    stage: task.stage,
    after: (task.after ?? []).map((key) => id(`agency:${key}`)),
    careful: task.careful ?? false,
    plans: null,
    everyDays: task.everyDays ?? null,
    rounds: 0,
    review: null,
    doneAt: task.state === "done" ? minutes(600) : null,
  })),
  startedAt: minutes(5000),
};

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
  for (const table of ["ion_control_records", "ion_board_tasks", "ion_goals", "ion_agencies"]) control.run(`DELETE FROM ${table}`);
  for (const record of [...agents, team, ...loops, ...crewAgents, crewTeam]) {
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
  for (const stage of stages) {
    control.run("INSERT INTO ion_goals(id, project_id, title, detail, done, created_at) VALUES (?, ?, ?, '', 0, ?)", [id(`stage:${stage}`), product.id, stage[0]!.toUpperCase() + stage.slice(1), minutes(5000)]);
  }
  for (const task of planned) {
    control.run(
      "INSERT INTO ion_board_tasks(id, number, project_id, goal_id, parent_id, title, detail, state, owner, thread, note, feedback, claim, revision, created_at, updated_at) VALUES (?, ?, ?, ?, NULL, ?, ?, ?, ?, NULL, ?, NULL, NULL, 1, ?, ?)",
      [task.id, task.number, product.id, id(`stage:${task.stage}`), task.title, task.detail, task.state, id(`crew:${task.role}`), task.note, minutes(5000), minutes(task.state === "done" ? 600 : 12)],
    );
  }
  control.run("INSERT INTO ion_agencies(project_id, body) VALUES (?, ?)", [product.id, JSON.stringify(agency)]);
  // The product outside its project, as Ion would know it after a launch.
  control.exec(`CREATE TABLE IF NOT EXISTS ion_products (project_id TEXT PRIMARY KEY,body TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS ion_mentions (project_id TEXT NOT NULL,id TEXT NOT NULL,at INTEGER NOT NULL,found_at INTEGER NOT NULL,body TEXT NOT NULL,PRIMARY KEY(project_id,id));
    DELETE FROM ion_products; DELETE FROM ion_mentions;`);
  control.run("INSERT INTO ion_products(project_id, body) VALUES (?, ?)", [
    product.id,
    JSON.stringify({
      settings: { site: "https://example.com", words: [], appStore: null, github: null },
      revenue: { currency: "eur", last: 124000, before: 98000, payments: 62, asOf: minutes(20) },
      revenueConnected: false,
      problems: [],
      seenAt: minutes(600),
    }),
  ]);
  for (const [key, source, author, text, rating, age] of [
    ["a", "App Store", "mossy_trail", "Worked the whole week in the valley without a signal. I would love to export a notebook as a PDF.", 5, 90],
    ["b", "Hacker News", "tkoss", "Does it keep photos at full size when it brings the notes together? Could not find it on the site.", null, 260],
    ["c", "GitHub", "ellen-w", "Photos turned sideways after sync on an older phone", null, 1500],
  ] as const) {
    control.run("INSERT INTO ion_mentions(project_id, id, at, found_at, body) VALUES (?, ?, ?, ?, ?)", [
      product.id,
      key,
      minutes(age),
      minutes(age),
      JSON.stringify({ id: key, source, author, text, url: "https://example.com/", at: minutes(age), rating }),
    ]);
  }
  const drafts = join(product.path, "marketing/posts");
  mkdirSync(drafts, { recursive: true });
  writeFileSync(join(drafts, "offline.md"), "---\nto: bluesky, linkedin, hacker news\ntitle: Notes that work where the signal does not\nwhen: 2027-01-12\n---\n\nWe spent a week in a valley without a signal and wrote down everything that broke. Field Notes now keeps text, photos and places together, and brings them home when you are back online.\n");
  writeFileSync(join(drafts, "photos.md"), "---\nto: mastodon, x\nwhen: 2027-01-14\n---\n\nOne thing we learned: nobody wants to choose a folder with cold fingers.\n");
  // Nobody starts by themselves: this copy is for looking, not for working.
  for (const { id: agentId } of [...agents, ...crewAgents]) control.run("INSERT OR IGNORE INTO ion_paused_agents(agent_id) VALUES (?)", [agentId]);
})();
control.close();

rmSync(join(folder, "composer-drafts.json"), { force: true });
const statePath = join(folder, "state.json");
const state = JSON.parse(readFileSync(statePath, "utf8"));
writeFileSync(statePath, JSON.stringify({ ...state, selected_project: trailhead.id, selected_session: null, open_tabs: undefined, right_panel_visible: false }, null, 2));
const settingsPath = join(folder, "daemon-settings.json");
const settings = existsSync(settingsPath) ? JSON.parse(readFileSync(settingsPath, "utf8")) : {};
writeFileSync(settingsPath, JSON.stringify({ ...settings, ion_onboarding: { version: 1, step: "gateway", dismissed: true } }, null, 2));
console.log(`Filled ${folder}: ${projects.length} projects, ${talks.length} conversations, ${board.length} board tasks, ${agents.length} agents, ${loops.length} loops.`);
