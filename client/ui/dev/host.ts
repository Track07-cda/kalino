// A stand-in for the app that holds the window, in the dev server only (npm run dev; the build never has it): it plays
// protocol/samples to the window as a first start shows them (the core not running at first, then running; no model
// yet, two permissions missing, the voice models coming down and failing) and as a session goes on (the user's words and a long reply coming in pieces under their
// keys; the island at #island too, with the microphone's loudness), and answers what the window sends roughly as the core and the app would, so the window can be seen and tried
// in a browser. Each event the window sends is checked against the schema; one that is not a message is an error in
// the console.
import Ajv2020 from "ajv/dist/2020";
import schema from "../../../protocol/schema.json";
import type * as P from "../src/gen/protocol";
import type { Host } from "../src/host";

const samples = import.meta.glob<unknown>("../../../protocol/samples/*.json", { eager: true, import: "default" });

function sample<T>(name: string): T {
  const found = samples[`../../../protocol/samples/${name}.json`];
  if (found === undefined) {
    throw new Error(`no sample ${name}`);
  }
  return structuredClone(found) as T;
}

const sendable = new Ajv2020({ strict: false })
  .compile({ ...schema, anyOf: [{ $ref: "#/$defs/event" }, { $ref: "#/$defs/hostEvent" }] });

let handler: ((m: P.Show | P.HostMessage) => void) | null = null;
const given = sample<P.Providers>("show-providers").providers;
let status: P.Status = { ...given, use: "", name: "", note: "", tone: "", models: [],
                         speech: given.speech && { ...given.speech, use: "" } };     // nothing picked yet: a first start
let missing = sample<P.HostMessage>("app-permissions").host.permissions?.missing ?? [];
let listening = false;
let config = sample<P.Config>("show-config").config;
let said = 0;
let clock = Promise.resolve();

/** Show `m` as it is now, `ms` after the last one shown. */
function later(ms: number, m: P.Show | P.HostMessage): void {
  const copy = structuredClone(m);
  clock = clock.then(() => new Promise((done) => setTimeout(() => {
    handler?.(copy);
    done();
  }, ms)));
}

/** The providers' status with these changes. */
function providers(changes: Partial<P.Status>): P.Providers {
  status = { ...status, ...changes };
  return { providers: status };
}

/** A voice model coming down again from the start, and done. */
function download(): void {
  const d = sample<P.Download>("show-download-running").download;
  for (const part of [0, 0.3, 0.7]) {
    later(600, { download: { ...d, done: Math.round(d.total * part) } });
  }
  later(600, { download: { ...d, done: d.total, state: "done" } });
}

/** The samples, as a first start and then a session show them. */
function replay(): void {
  later(0, { providers: status });
  later(100, { config });
  later(100, sample("app-listening"));
  later(100, sample("app-core"));
  later(100, { host: { permissions: { missing } } });
  later(300, { host: { core: { running: true, lines: [] } } });
  later(300, sample("show-chat-note"));
  const user = sample<P.Chat>("show-chat-user");
  const words = user.chat.text.split(" ");
  words.forEach((_, i) => later(350, { chat: { ...user.chat, text: words.slice(0, i + 1).join(" ") } }));
  later(500, sample("show-state-acting"));
  const reply = sample<P.Chat>("show-chat-assistant");
  later(600, { chat: { who: "assistant", key: reply.chat.key, text: reply.chat.text.split(" ").slice(0, 2).join(" ") } });
  later(700, reply);
  later(600, sample("show-state-choose-box"));
  later(900, sample("show-state-done"));
  later(100, sample("show-caption"));
  later(100, sample("app-island"));
}

/** Loudness for the island while listening. */
setInterval(() => listening && handler?.({ host: { level: Math.random() * 0.8 } }), 150);

/** Every provider: the models' and speech recognition's. */
function everyProvider(): P.Provider[] {
  return [...status.groups.flatMap((g) => g.providers), ...(status.speech?.providers ?? [])];
}

/** A provider's fields after a set (and a sign-in), and whether it is ready then. */
function setFields(id: string, given: P.Settings, signedIn = false): void {
  for (const p of everyProvider().filter((p) => p.id === id)) {
    for (const f of p.fields) {
      const v = given[f.name];
      if (v !== undefined) {
        f.missing = false;
        if (f.secret) {
          f.set = true;
        } else {
          f.value = v;
        }
      }
    }
    const login = p.needs.includes("login") && !signedIn ? ["login"] : [];
    p.needs = [...login, ...p.fields.filter((f) => f.missing).map((f) => f.name)];
    p.ready = !p.needs.length;
    p.detail = p.ready ? "" : `still to fill in: ${p.needs.join(", ")}`;
  }
}

/** Use a provider with its model (the one given, else its own). */
function use(id: string, model: string): void {
  const provider = status.groups.flatMap((g) => g.providers).find((p) => p.id === id);
  const named = model || (provider?.fields.find((f) => f.name === "model")?.value ?? "");
  status.use = id;
  status.name = `${provider?.title ?? id} ${named}`;
  const models = given.models.some((m) => m.provider === id) ? given.models
    : [{ provider: id, title: provider?.title ?? id, model: named, on: true }, ...given.models];
  status.models = models.map((m) => ({ ...m, on: m.provider === id && m.model === named }));
}

function answer(e: P.Event | P.HostEvent): void {
  switch (e.kind) {
    case "say":
      said++;
      later(0, { chat: { who: "user", text: e.text, key: `typed${said}` } });
      later(300, { state: "Acting", status: "Acting", label: "Think it over" });
      later(900, { chat: { who: "assistant", text: `The stand-in host heard: ${e.text}`, key: `r${said}` } });
      later(300, { state: "Done", status: "Done", label: "" });
      break;
    case "stop":
      later(0, { state: "Stopped", status: "Stopped", label: "" });
      later(0, { chat: { who: "note", text: "Stopped" } });
      break;
    case "use":
      setFields(e.provider, e.set ?? {});
      if (status.speech?.providers.some((p) => p.id === e.provider)) {    // how the user is heard
        status.speech = { ...status.speech, use: e.provider };
        later(200, providers({ note: "Speech recognition: " + e.provider, tone: "ok" }));
        if (e.provider === "local") {
          download();
        }
        break;
      }
      use(e.provider, e.set?.model ?? "");
      later(200, providers({ note: `Switched to ${status.name}`, tone: "ok" }));
      break;
    case "set":
      setFields(e.provider, e.set);
      later(200, providers({ note: "Saved", tone: "ok" }));
      break;
    case "logout":
      later(200, providers({ account: { signed_in: false, email: "", waiting: false }, note: "Signed out", tone: "ok" }));
      break;
    case "login":
      later(200, providers({ account: { signed_in: false, email: "", waiting: true }, tone: "wait",
                             note: "Sign in to ChatGPT in the browser, allow it, then come back here" }));
      setFields(e.provider, {}, true);
      later(2500, providers({ account: { signed_in: true, email: "you@example.com", waiting: false },
                              note: "Signed in as you@example.com", tone: "ok" }));
      break;
    case "update": {
      const { note, tone, update } = sample<P.Providers>("show-providers-updating").providers;
      later(200, providers({ note, tone, update }));
      later(3000, providers({ note: "Kalino 0.2.6 is up to date", tone: "ok",
                              update: { ...update!, version: "", busy: false, note: "Kalino 0.2.6 is up to date", tone: "ok",
                                        title: "Up to date", pick: false } }));
      break;
    }
    case "permissions":
      missing = missing.filter((m) => m !== e.open);
      later(1200, { host: { permissions: { missing } } });
      break;
    case "listen":
      listening = e.on;
      later(100, { host: { listening } });
      break;
    case "configure": {                     // kept as the core keeps it, and the app does its own
      const name = e.name;
      config = config.map((i) => (i.name === name ? { ...i, value: e.reset ? i.default : (e.value ?? i.value) } : i));
      later(100, { config });
      if (name === "always_listen") {
        const always = config.find((i) => i.name === name)?.value === true;
        listening = always || listening;
        later(100, { host: { always, listening } });
      }
      break;
    }
    case "folder": {                        // as if the user chose a folder beside the one it has
      const name = e.name;
      config = config.map((i) => (i.name === name ? { ...i, value: `${e.at ?? ""}-new` } : i));
      later(400, { config });
      break;
    }
    case "retry":
      download();
      break;
    case "new":
    case "signin":
    case "quit":
    case "hide":
    case "minimize":
    case "layout":
    case "unfold":
    case "fit":
      break;
  }
}

const host: Host = {
  lang: "en",
  texts: {},
  send(e) {
    if (!sendable(e)) {
      console.error("the window sent what is no message", e, sendable.errors);
      return;
    }
    console.info("the window sent", e);
    answer(e);
  },
  on(h) {
    handler = h;
    replay();
  },
};

window.kalino = host;
document.documentElement.style.background = "linear-gradient(135deg, #5b7fa6, #9fb7cf)";
