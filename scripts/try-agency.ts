// Lets a real crew make a small product in a throwaway copy, with the agents
// signed in on this computer. It spends their plans, so it has a run limit.
//
//   bun scripts/try-agency.ts start <folder> [runs]   set up and start
//   bun scripts/try-agency.ts watch <folder>          until something needs you
//   bun scripts/try-agency.ts yes <folder> <number>   allow or accept a task
//   bun scripts/try-agency.ts say <folder> <number> <text>
//   bun scripts/try-agency.ts stop <folder>
//   bun scripts/try-agency.ts resume <folder>         go on with the latest build
import { spawn } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, openSync, readFileSync, writeFileSync } from "node:fs";
import { delimiter, join, resolve } from "node:path";
import { WakuClient } from "../packages/waku-client/src/client";
import type { Board, Command, ResponsePayload } from "../packages/waku-client/src/generated";

const root = resolve(import.meta.dir, "..");
const [action = "watch", target = "", ...rest] = process.argv.slice(2);
if (!target) throw new Error("Name a folder for the trial");
const folder = resolve(target);
const saved = join(folder, "trial.json");
type Trial = { address: string; token: string; pid: number; project: string };

const IDEA = `Tally: one small web page for people who count things while walking, such as birds, laps or cars. A big button adds one. Several counters with names. Everything stays in the browser and works offline. No account and no server.

Keep all of it very small, because this is a trial. Plain HTML, CSS and JavaScript, no framework and no packages. At most two tasks to build it. Every document at most one page. Nothing may be published, deployed or posted anywhere, and nobody signs up for anything: "online" means that it is served on this computer at http://localhost:4477.`;

/** Programs that could make something public are out of reach. */
function fenced() {
  const fence = join(folder, "fence");
  mkdirSync(fence, { recursive: true });
  for (const name of ["gh", "vercel", "wrangler", "netlify", "surge", "firebase", "fly", "flyctl", "heroku", "aws", "gcloud", "az"]) {
    writeFileSync(join(fence, `${name}.cmd`), `@echo Not available in this trial 1>&2\r\n@exit /b 1\r\n`);
    writeFileSync(join(fence, name), `#!/bin/sh\necho "Not available in this trial" >&2\nexit 1\n`, { mode: 0o755 });
  }
  const { PATH, Path, ...env } = process.env;
  return {
    ...env,
    PATH: `${fence}${delimiter}${PATH ?? Path ?? ""}`,
    GH_TOKEN: "none", GITHUB_TOKEN: "none", VERCEL_TOKEN: "none", CLOUDFLARE_API_TOKEN: "none", NETLIFY_AUTH_TOKEN: "none",
    GIT_TERMINAL_PROMPT: "0",
  };
}

async function connect(trial: Trial) {
  const client = new WakuClient({ address: trial.address, token: trial.token, requestTimeoutMs: 120_000 });
  await client.connect();
  const ask = (command: Command) => client.request(command) as Promise<ResponsePayload>;
  const board = async () => {
    const answer = await ask({ type: "loadBoard", projectId: null } as unknown as Command);
    return (answer as unknown as { board: Board }).board;
  };
  return { client, ask, board };
}
const read = (): Trial => JSON.parse(readFileSync(saved, "utf8"));

async function launch(): Promise<Omit<Trial, "project">> {
  const token = crypto.randomUUID();
  const log = openSync(join(folder, "daemon.log"), "a");
  const out = join(folder, "ready.json");
  // A copy, so that the next build is not kept from replacing it.
  const program = `waku-daemon${process.platform === "win32" ? ".exe" : ""}`;
  copyFileSync(join(root, "target/debug", program), join(folder, program));
  const child = spawn(join(folder, program), ["--bind", "127.0.0.1:0"], {
    detached: true, stdio: ["ignore", openSync(out, "w"), log], windowsHide: true,
    env: { ...fenced(), WAKU_DAEMON_TOKEN: token, ION_DEBUG_DATA: join(folder, "data") },
  });
  child.unref();
  for (let tries = 0; tries < 100; tries += 1) {
    await Bun.sleep(100);
    const line = existsSync(out) ? readFileSync(out, "utf8").split("\n")[0] : "";
    if (line) return { address: JSON.parse(line).address, token, pid: child.pid! };
  }
  throw new Error("The daemon did not start");
}

function show(board: Board) {
  const agency = board.agencies[0];
  const lines = board.tasks.map((task) => {
    const entry = agency?.tasks.find((other) => other.taskId === task.id);
    const review = entry?.review ? " (in review)" : "";
    const rounds = entry?.rounds ? ` rounds=${entry.rounds}` : "";
    return `#${task.number} ${entry?.stage ?? "-"} ${task.state}${review}${rounds} ${task.title}`;
  });
  return { text: `${agency?.stage}${agency?.waiting ? " waiting" : ""}${agency?.paused ? " paused" : ""}\n  ${lines.join("\n  ")}`, agency };
}

if (action === "start") {
  if (existsSync(saved)) throw new Error("This folder already has a trial");
  mkdirSync(join(folder, "data"), { recursive: true });
  const product = join(folder, "tally");
  mkdirSync(join(product, ".ion"), { recursive: true });
  // The crew that ships with Ion, with its smallest model everywhere.
  const plan = JSON.parse(readFileSync(join(root, "crates/waku-protocol/src/agency/blueprint.json"), "utf8"));
  for (const role of plan.roles) role.strength = "fast";
  writeFileSync(join(product, ".ion/agency.json"), JSON.stringify(plan, null, 2));
  const daemon = await launch();
  const project = crypto.randomUUID();
  const { client, ask } = await connect({ ...daemon, project });
  await ask({ type: "saveTaskState", projects: [{ id: project, name: "tally", path: product, created_at: Math.floor(Date.now() / 1000) }], liveSessionIds: [], sessions: [] } as unknown as Command);
  await ask({ type: "saveWorkBudget", scope: "project", id: project, budget: { tokens: null, minutes: 240, runs: Number(rest[0] ?? 70) } } as unknown as Command);
  const codex = join(root, "temp/model-cache/codex.json");
  const model = existsSync(codex) ? JSON.parse(readFileSync(codex, "utf8")).find((entry: { isDefault?: boolean; is_default?: boolean }) => entry.isDefault ?? entry.is_default)?.id : undefined;
  await ask({ type: "startAgency", start: { projectId: project, idea: IDEA, from: "idea", autonomy: "onlyCareful", harnesses: [{ provider: "claude", accountId: null }, { provider: "codex", accountId: null, ...(model ? { model } : {}) }] } } as unknown as Command);
  writeFileSync(saved, JSON.stringify({ ...daemon, project }));
  console.log(`Started. Tester and security use Codex ${model ?? "with its own default"}.`);
  client.disconnect();
} else if (action === "resume") {
  writeFileSync(saved, JSON.stringify({ ...(await launch()), project: read().project }));
  console.log("Goes on");
} else if (action === "stop") {
  process.kill(read().pid);
  console.log("Stopped");
} else {
  const { client, ask, board } = await connect(read());
  if (action === "yes" || action === "say") {
    const number = Number(rest[0]);
    const task = (await board()).tasks.find((other) => other.number === number);
    if (!task) throw new Error(`There is no task #${number}`);
    const accept = action === "yes" && task.state === "review";
    await ask({ type: "moveBoardTask", id: task.id, expectedRevision: task.revision, state: accept ? "done" : "ready", message: action === "say" ? rest.slice(1).join(" ") : null } as unknown as Command);
    console.log(`#${number} ${accept ? "accepted" : "goes on"}`);
  } else {
    let last = "";
    let idle = 0;
    const until = Date.now() + Number(rest[0] ?? 9) * 60_000;
    while (Date.now() < until) {
      const now = await board();
      const { text, agency } = show(now);
      if (text !== last) {
        console.log(`${new Date().toLocaleTimeString()} ${text.split("\n").filter((line, index) => index === 0 || !last.includes(line)).join("\n")}`);
        last = text;
      }
      const stuck = now.tasks.filter((task) => task.state === "blocked");
      const working = now.tasks.some((task) => task.state === "working" || task.state === "ready") || agency?.tasks.some((entry) => entry.review);
      // Between two tasks nobody works for a moment.
      idle = working ? 0 : idle + 1;
      if (idle > 8 || stuck.length) {
        for (const task of stuck) console.log(`NEEDS YOU #${task.number} ${task.title}: ${task.note}`);
        if (idle > 8) console.log("Nobody is working.");
        break;
      }
      await Bun.sleep(2_000);
    }
  }
  client.disconnect();
}
