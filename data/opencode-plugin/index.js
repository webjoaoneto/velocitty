import { spawn } from "node:child_process";
import fs from "node:fs";

const BIN = "__VELOCITTY_BIN__";
const STATUS_FILE = process.env.VELOCITTY_STATUS_FILE;
// Only a private server (`serve --stdio`) inherits the env of the tab that launched it.
const ENABLED = Boolean(STATUS_FILE) && process.argv.includes("--stdio");
const USAGE_FILE = STATUS_FILE ? STATUS_FILE.replace(/\.json$/, "") + ".opencode.jsonl" : "";

const HOOK_EVENTS = new Set([
  "session.execution.started",
  "session.step.started",
  "permission.asked",
  "permission.replied",
  "session.execution.succeeded",
  "session.execution.interrupted",
  "session.execution.failed",
]);

let queue = Promise.resolve();
const prompts = new Map();
let model;

function runHook(event, payload) {
  queue = queue.then(
    () =>
      new Promise((resolve) => {
        try {
          const child = spawn(BIN, ["agent-hook", event], { stdio: ["pipe", "ignore", "ignore"] });
          child.on("error", resolve);
          child.on("close", resolve);
          child.stdin.on("error", () => {});
          child.stdin.end(JSON.stringify(payload));
        } catch {
          resolve();
        }
      }),
  );
}

function appendUsage(line) {
  try {
    fs.appendFileSync(USAGE_FILE, JSON.stringify(line) + "\n", { mode: 0o600 });
  } catch {}
}

function handle(ev) {
  const data = ev?.data ?? ev?.properties ?? {};
  const sessionID = data.sessionID;
  switch (ev?.type) {
    case "session.inbox.enqueued": {
      const text = data.item?.payload?.text;
      if (sessionID && typeof text === "string") prompts.set(sessionID, text);
      return;
    }
    case "session.step.started":
      if (data.model?.id) model = data.model.id;
      break;
    case "session.step.ended":
      if (data.tokens) {
        appendUsage({ type: "opencode.usage", sessionID, id: data.assistantMessageID, model, tokens: data.tokens });
      }
      return;
  }
  if (!HOOK_EVENTS.has(ev?.type)) return;
  const payload = { hook_event_name: ev.type, transcript_path: USAGE_FILE };
  if (sessionID) payload.session_id = sessionID;
  if (model) payload.model = model;
  if (ev.type === "session.execution.started" && prompts.has(sessionID)) {
    payload.prompt = prompts.get(sessionID);
    prompts.delete(sessionID);
  }
  runHook(ev.type, payload);
}

export default {
  id: "velocitty-status",
  setup: async (ctx) => {
    if (!ENABLED || globalThis.__velocittyStatus) return;
    globalThis.__velocittyStatus = true;
    (async () => {
      try {
        for await (const ev of ctx.event.subscribe()) handle(ev);
      } catch {}
    })();
  },
};
