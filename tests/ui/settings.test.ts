// The settings built from what the core says of its providers (protocol/samples: show-providers, and the same while an
// update is under way), and the events each choice sends, every one a message the schema knows.
import { afterEach, describe, expect, it } from "vitest";
import type * as P from "../../client/ui/src/gen/protocol";
import { atDefault, card, changeKeys, changes, complete, configure, listed, needsLogin, pick, save, shelves, shown, update, useIt } from "../../client/ui/src/settings";
import { sample, wrong } from "./protocol";

const status = sample<P.Providers>("show-providers").providers;
const updating = sample<P.Providers>("show-providers-updating").providers;
const config = sample<P.Config>("show-config").config;
const providers = Object.fromEntries(status.groups.flatMap((g) => g.providers).map((p) => [p.id, p]));

/** The event, once the schema has found nothing wrong with it. */
function checked<T>(e: T): T {
  expect(wrong("event", e)).toEqual([]);
  return e;
}

afterEach(() => {
  delete (globalThis as { kalino?: unknown }).kalino;
});

describe("the settings", () => {
  it("say on top which model is in use, the account and the last word, each in its tone", () => {
    expect(card(status)).toEqual([{ text: `Model: ${status.name}`, tone: "ok" }]);      // "Switched to" it: no more
    const checked = { ...status, note: "DeepSeek accepted the key" };
    expect(card(checked)).toEqual([{ text: `Model: ${status.name}`, tone: "ok" }, { text: checked.note, tone: "ok" }]);
    expect(card(null)).toEqual([{ text: "Model: not connected", tone: "wait" }]);
    const signedIn = { ...status, note: "", account: { signed_in: true, email: "you@example.com", waiting: false } };
    expect(card(signedIn)[1]).toEqual({ text: "Signed in to ChatGPT as you@example.com", tone: "ok" });
    const waiting = { ...status, use: "", name: "", account: { signed_in: false, email: "", waiting: true } };
    expect(card(waiting).map((s) => s.tone)).toEqual(["wait", "wait", "ok"]);
    expect(card(waiting)[0].text).toBe("Model: not selected");      // a core, and no model in use yet
  });

  it("say them in the user's language, from the host's lines", () => {
    (globalThis as { kalino?: unknown }).kalino = {
      lang: "xx", texts: { "Model: {name}": "MODEL {name}" }, send() {}, on() {},
    };
    expect(card(status)[0].text).toBe(`MODEL ${status.name}`);
  });

  it("list the models under their providers, and picking one uses it", () => {
    expect(shelves(status).map((s) => [s.title, s.models.map((m) => m.model)])).toEqual([
      ["DeepSeek", ["deepseek-flash"]],
      ["Your own server", ["qwen4-35b", "qwen4-9b"]],
    ]);
    const served = { ...status, models: [...status.models.slice(1), status.models[0]] };   // in use: listed first
    expect(shelves(served).map((s) => s.title)).toEqual(["DeepSeek", "Your own server"]);   // still where they were
    expect(checked(pick(status.models[0]))).toEqual(sample("event-use"));
    expect(checked(pick(status.models[2]))).toEqual({ kind: "use", provider: "server", set: { model: "qwen4-9b" } });
  });

  it("sign in first where a provider needs it", () => {
    const chatgpt = providers.chatgpt;
    expect(needsLogin(chatgpt)).toBe(true);
    expect(checked(useIt(chatgpt, {}))).toEqual(sample("event-login"));
  });

  it("use a provider once nothing it needs is missing, with what was typed", () => {
    const claude = providers.claude;
    expect(complete(claude, {})).toBe(false);
    expect(useIt(claude, {})).toBeNull();
    expect(useIt(claude, { key: "   " })).toBeNull();
    expect(checked(useIt(claude, { key: " sk-test " }))).toEqual({ kind: "use", provider: "claude", set: { key: "sk-test" } });
    const server = providers.server;
    expect(useIt(server, {})).toBeNull();
    expect(checked(useIt(server, { model: "qwen4-9b" }))).toEqual({ kind: "use", provider: "server", set: { model: "qwen4-9b" } });
    expect(checked(useIt(providers.deepseek, {}))).toEqual({ kind: "use", provider: "deepseek", set: {} });
  });

  it("keep what changed: a secret typed, any other field changed", () => {
    const deepseek = providers.deepseek;
    expect(changes(deepseek, { key: "", cap: "5", model: " deepseek-flash " })).toEqual({});
    expect(save(deepseek, { cap: "5" })).toBeNull();
    expect(checked(save(deepseek, { key: "sk-example", cap: " 10 " })))
      .toEqual({ kind: "set", provider: "deepseek", set: { key: "sk-example", cap: "10" } });
    expect(changes(providers.server, { url: "" })).toEqual({ url: "" });       // a value may be emptied; a secret not
  });

  it("offer Kalino's update in the core's words, to pick while the core says it does something", () => {
    const item = update(status);
    expect(item?.text).toBe("Check for updates");
    expect(checked(item?.event)).toEqual(sample("event-update"));
    expect(update(sample<P.Providers>("show-providers-newer").providers))                   // the daily look's
      .toMatchObject({ text: "Update to 0.3.0", newer: true, event: { kind: "update" } });
    expect(update(updating)).toEqual({ text: "Checking for updates…", newer: false, busy: true, event: null,
                                       version: "0.2.6", error: "" });                  // what is under way, said
    const at = (u: Partial<P.Status["update"]>) => update({ ...status, update: { ...status.update!, ...u } });
    expect(at({ note: "Kalino 0.2.6 is up to date", tone: "ok", title: "Up to date", pick: false }))
      .toMatchObject({ text: "Up to date", event: null });
    expect(at({ note: "Kalino could not be updated: no network", tone: "error" }))   // another try, and why not
      .toMatchObject({ text: "Check for updates", event: { kind: "update" }, error: "Kalino could not be updated: no network" });
    expect(item?.version).toBe("0.2.6");                                              // this version, always
    const { title: _t, pick: _p, ...older } = status.update!;                        // an older core
    expect(update({ ...status, update: older as P.Status["update"] }))
      .toMatchObject({ text: "Check for updates", event: { kind: "update" } });
    expect(update({ ...status, update: undefined })).toBeNull();
    expect(update(null)).toBeNull();
  });

  it("draw Kalino's other settings as the core sends them, and set each with configure", () => {
    const named = Object.fromEntries(config.map((i) => [i.name, i]));
    expect(config.map((i) => i.name))
      .toEqual(["lang", "records", "listen_key", "always_listen", "fast", "effort", "steps", "check_updates"]);
    expect(checked(configure(named.lang, "zh"))).toEqual({ kind: "configure", name: "lang", value: "zh" });
    expect(shown(named.lang, "")).toBe("Follow the system");                     // by the name the core gives it
    expect(checked(configure(named.always_listen, false))).toEqual({ kind: "configure", name: "always_listen", value: false });
    expect(checked(configure(named.effort, "medium"))).toEqual({ kind: "configure", name: "effort", value: "medium" });
    expect(checked(configure(named.steps, "50"))).toEqual({ kind: "configure", name: "steps", value: "50" });
    expect(shown(named.steps, "")).toBe("30");                                  // the most steps a reply takes
    expect(checked(configure(named.records, "/home/u/Elsewhere"))).toEqual(
      { kind: "configure", name: "records", value: "/home/u/Elsewhere" });
    expect(checked(configure(named.records, null))).toEqual({ kind: "configure", name: "records", reset: true });
    expect(shown(named.listen_key, "Right Command")).toBe("Right Command");     // the app's names for its keys
    expect([listed(named.listen_key, "Right Command"), listed(named.listen_key, "")]).toEqual([true, false]);
    expect([changeKeys(), wrong("hostEvent", changeKeys())]).toEqual([sample("host-shortcut"), []]);   // the app's to do
    expect(checked(configure(named.listen_key, null))).toEqual({ kind: "configure", name: "listen_key", reset: true });
    expect(listed(named.always_listen, "")).toBe(true);                         // the app watches no keys: no shortcut
    expect(shown(named.records, "")).toBe(named.records.value);
    expect(shown(named.always_listen, "")).toBe("");                            // its switch shows it
    expect(shown(named.effort, "")).toBe("Low");                                // a choice by the name the core gives it
    expect(atDefault(named.records) && atDefault(named.effort)).toBe(true);
    expect(atDefault({ ...named.effort, value: "medium" })).toBe(false);
  });

  it("say why a value was not taken, in its item's note", () => {
    const refused = sample<P.Config>("show-config-refused").config;
    expect(refused.find((i) => i.name === "records")?.note).toContain("cannot be written");
  });
});

