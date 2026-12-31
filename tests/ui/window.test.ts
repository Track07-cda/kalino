// The whole window on a page, its host a stand-in: what the core shows (every protocol sample) is drawn, and what the
// user does there is sent, each a message the schema knows.
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import App from "../../client/ui/src/App.svelte";
import type * as P from "../../client/ui/src/gen/protocol";
import { SAMPLES, sample, unsendable } from "./protocol";

let sent: unknown[];
let show: (m: P.Show | P.HostMessage) => void;
let app: ReturnType<typeof mount>;

beforeEach(() => {
  sent = [];
  let handler: ((m: P.Show | P.HostMessage) => void) | undefined;
  (globalThis as { kalino?: unknown }).kalino = {
    lang: "en", texts: {}, send: (e: unknown) => sent.push(e), on: (h: (m: P.Show | P.HostMessage) => void) => (handler = h),
  };
  app = mount(App, { target: document.body });
  show = (m) => {
    handler?.(m);
    flushSync();
  };
});

afterEach(() => {
  for (const e of sent) {
    expect(unsendable(e), JSON.stringify(e)).toEqual([]);
  }
  unmount(app);
  delete (globalThis as { kalino?: unknown }).kalino;
});

const all = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];
const one = (selector: string) => document.querySelector<HTMLElement>(selector)!;
const text = (selector: string) => all(selector).map((e) => e.textContent?.trim());
const button = (label: string) => one(`button[aria-label="${label}"]`);
/** The switch for hearing the user all the time, among the settings' switches. */
const alwaysSwitch = () => all('[role="switch"]').find((b) => b.textContent?.includes("Always listen"))!;

function click(el: HTMLElement): void {
  el.click();
  flushSync();
}

function type(el: HTMLInputElement | HTMLTextAreaElement, value: string): void {
  el.value = value;
  el.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

function key(el: HTMLElement, init: KeyboardEventInit): void {
  el.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init }));
  flushSync();
}

/** The settings, opened from the head. */
/** The settings opened from the head: from the small panel, the app is asked for the large window first, which the
 *  tests below take as given (sent then holds what the settings send). */
function settings(): void {
  click(button("Settings"));
  if (sent.length && JSON.stringify(sent.at(-1)) === JSON.stringify({ kind: "layout", as: "window" })) {
    sent.length = 0;
  }
}

describe("the window", () => {
  it("takes every message the core and its app show, the guide first while something is still to set up", () => {
    for (const name of SAMPLES.filter((n) => n.startsWith("show-") || n.startsWith("app-"))) {
      show(sample(name));
    }
    expect(one(".title").textContent?.trim()).toBe("Settings");             // as the app asked (app-view-settings)
    click(button("Back"));
    expect(text(".guide h2")).toEqual(["Grant permissions"]);     // a model is ready: the next step
    click(one(".later button"));
    expect(text(".bubbled .words")).toEqual(["I opened the calculator.", "open the calculator"]);    // by name
    expect(text("header .status")).toEqual(["Not connected"]);       // as the app says (app-core)
  });

  it("draws the user's words on the right, the assistant's with their detail, and a note in its tone", () => {
    show(sample("show-chat-user"));
    show(sample("show-chat-assistant"));
    show(sample("show-chat-note"));
    show({ chat: { who: "note", text: "Paused" } });
    expect(all(".bubbled").map((e) => e.classList.contains("user"))).toEqual([true, false]);
    expect(text(".detail")).toEqual(["Clicked Calculator in the Dock"]);
    expect(text(".note .words")).toEqual([sample<P.Chat>("show-chat-note").chat.text, "Paused"]);
    expect(all(".note").map((e) => e.querySelectorAll("svg").length)).toEqual([1, 0]);   // the tone's icon
  });

  it("rewrites the user's bubble as more words come, and a keyed line where it is", () => {
    const user = sample<P.Chat>("show-chat-user");
    show({ chat: { ...user.chat, text: "open" } });
    show(user);
    expect(text(".bubbled .words")).toEqual(["open the calculator"]);
    const reply = sample<P.Chat>("show-chat-assistant");
    show({ chat: { ...reply.chat, text: "Opening" } });
    show({ chat: { who: "user", text: "thanks", key: "u2" } });
    show(reply);
    expect(text(".bubbled .words")).toEqual(["open the calculator", "I opened the calculator.", "thanks"]);
  });

  it("marks a step that did not work in its bubble, where it is", () => {
    const step = { who: "assistant", text: "Switch to Files", key: "s1" } as const;
    show({ chat: step });
    show({ chat: { who: "user", text: "and the PDF", key: "u2" } });
    expect(all(".bubbled .bubble").map((e) => e.querySelectorAll("svg").length)).toEqual([0, 0]);
    show({ chat: { ...step, tone: "error" } });
    expect(text(".bubbled .words")).toEqual(["Switch to Files", "and the PDF"]);
    expect(all(".bubbled .bubble").map((e) => e.querySelectorAll("svg").length)).toEqual([1, 0]);   // its tone's icon
  });

  it("says how the run stands under the title, and nothing while it rests", () => {
    show(sample("show-state-acting"));
    expect(text("header .status")).toEqual(["Acting"]);
    expect(text("header .label")).toEqual(["Click “Save”"]);
    show({ state: "Listening", status: "Listening" });
    expect(all("header .state")).toEqual([]);
  });

  it("says a stopped run no more once the user speaks again, and says the state that comes after", () => {
    show({ chat: { who: "user", text: "stop", key: "u1" } });
    show({ state: "Paused", status: "Paused" });
    show({ chat: { who: "user", text: "stop", key: "u1" } });
    expect(text("header .status")).toEqual(["Paused"]);
    show({ chat: { who: "user", text: "open the", key: "u2" } });
    expect(all("header .state")).toEqual([]);
    show(sample("show-state-acting"));
    expect(text("header .status")).toEqual(["Acting"]);
    show({ chat: { who: "user", text: "and save it", key: "u3" } });
    expect(text("header .status")).toEqual(["Acting"]);
  });

  it("sends what is typed on Enter, trimmed, and nothing for an empty box or a word still being put together", () => {
    const box = one("textarea") as HTMLTextAreaElement;
    type(box, "   ");
    key(box, { key: "Enter" });
    type(box, "open the");
    key(box, { key: "Enter", isComposing: true });
    key(box, { key: "Enter", keyCode: 229 });
    key(box, { key: "Enter", shiftKey: true });
    expect(sent).toEqual([]);
    type(box, "  open the calculator ");
    key(box, { key: "Enter" });
    expect(sent).toEqual([sample("event-say")]);
    expect(box.value).toBe("");
  });

  it("stops what is under way, and begins a new conversation from an empty one", () => {
    show(sample("show-chat-user"));
    click(button("Stop"));
    click(button("New conversation"));
    expect(sent).toEqual([sample("host-stop"), sample("event-new")]);
    expect(all(".bubbled")).toEqual([]);
  });

  it("switches between the small panel and the large window, and asks the app to dock or enlarge it", () => {
    click(button("Large window"));
    expect(one(".window").classList.contains("large")).toBe(true);
    expect(all("button").filter((b) => b.getAttribute("aria-label") === "Minimize")).toEqual([]);   // the system's
    click(button("Small window"));
    expect(one(".window").classList.contains("large")).toBe(false);
    expect(sent).toEqual([sample("host-layout"), { kind: "layout", as: "panel" }]);
  });

  it("goes into the island as the user speaks, once, and stays while pinned", () => {
    show({ host: { layout: "panel" } });
    show({ caption: "open the" });
    show({ caption: "open the mail" });
    expect(sent).toEqual([{ kind: "layout", as: "island" }]);
    show({ caption: "" });
    show({ caption: "and reply" });
    expect(sent).toEqual([{ kind: "layout", as: "island" }, { kind: "layout", as: "island" }], "once for each thing said");
    sent.length = 0;
    show({ host: { layout: "panel" } });
    click(button("Pin window"));
    show({ caption: "and reply" });
    expect(sent).toEqual([]);
    expect(button("Unpin window").classList.contains("lit")).toBe(true);
  });

  it("opens the view its app asks for: the settings from the menu, and back", () => {
    show(sample("app-view-settings") as P.HostMessage);
    expect(one(".title").textContent?.trim()).toBe("Settings");
    show({ host: { view: "conversation" } });
    expect(one(".title").textContent?.trim()).toBe("Kalino");
  });

  it("asks the app to minimize the window, and to hide it", () => {
    click(button("Minimize"));
    click(button("Hide window"));
    expect(sent).toEqual([sample("host-minimize"), sample("host-hide")]);
  });

  it("checks the provider in use, and only that one, however many are ready", () => {
    const providers = sample<P.Show & { providers: P.Status }>("show-providers").providers;
    show({ providers: { ...providers, groups: providers.groups.map((g) => ({ ...g,
      providers: g.providers.map((p) => (p.id === "chatgpt" ? { ...p, ready: true } : p)) })) } });
    settings();
    const checked = (part: string) => all(`${part} .provider`).filter((p) => p.querySelector(".mark svg"))
      .map((p) => p.querySelector(".title")?.textContent);
    expect(checked(".main")).toEqual(["DeepSeek", "On this computer"]);     // the model's, then the way of hearing
    expect(checked(".side")).toEqual([]);
  });

  it("uses a ready provider at a click on its row; opens one that needs something, the one in use, or by its arrow", () => {
    const providers = sample<P.Show & { providers: P.Status }>("show-providers").providers;
    const ready = (p: P.Provider) => ({ ...p, ready: true, needs: [], detail: "",
                                        fields: p.fields.map((f) => ({ ...f, missing: false, set: f.secret ? true : f.set })) });
    show({ providers: { ...providers, groups: providers.groups.map((g) => ({ ...g,
      providers: g.providers.map((p) => (p.id === "openai" ? ready(p) : p)) })) } });
    settings();
    const line = (title: string) => all(".provider").find((e) => e.querySelector(".title")?.textContent === title)!;
    click(line("OpenAI").querySelector<HTMLElement>(".head")!);
    expect(sent).toEqual([{ kind: "use", provider: "openai", set: {} }]);
    expect(all(".provider form")).toEqual([]);
    click(line("Claude").querySelector<HTMLElement>(".head")!);           // a key still to give
    expect(all(".provider form").length).toBe(1);
    click(line("DeepSeek").querySelector<HTMLElement>(".head")!);         // in use: what to change
    expect(line("DeepSeek").querySelector("form")).not.toBeNull();
    click(line("OpenAI").querySelector<HTMLElement>(".more")!);
    expect(line("OpenAI").querySelector("form")).not.toBeNull();
    expect(sent.length).toBe(1);
  });

  it("minimizes the window while the browser signs in to ChatGPT, and shows it again after", () => {
    const providers = sample<P.Show & { providers: P.Status }>("show-providers").providers;
    const account = (waiting: boolean, signed_in: boolean) =>
      ({ providers: { ...providers, account: { signed_in, email: signed_in ? "you@example.com" : "", waiting } } });
    show(account(false, false));
    show(account(true, false));
    expect(sent).toEqual([{ kind: "minimize" }]);
    show(account(true, false));
    show(account(false, true));
    expect(sent).toEqual([{ kind: "minimize" }, { kind: "layout", as: "panel" }]);
  });

  it("picks a model in the settings, and goes back to the conversation", () => {
    settings();
    expect(text(".card .said")).toEqual(["Model: not connected"]);
    show(sample("show-providers"));
    expect(text(".item")).toContain("qwen4-9b");
    click(all(".item").find((e) => e.textContent?.trim() === "qwen4-9b")!);
    expect(sent).toEqual([{ kind: "use", provider: "server", set: { model: "qwen4-9b" } }]);
    click(button("Back"));
    expect(all("textarea").length).toBe(1);
  });

  it("picks from a pop-up among a provider's many models, the one in use chosen in it", () => {
    settings();
    const status = sample<P.Show>("show-providers").providers;
    const many = Array.from({ length: 9 }, (_, i) => ({ provider: "openai", title: "OpenAI", model: `gpt-${i}`,
                                                        on: i === 4 }));
    show({ providers: { ...status, models: many } });
    const select = one('select[aria-label="OpenAI"]') as HTMLSelectElement;
    expect([all(".item.model").length, select.value]).toEqual([1, "gpt-4"]);
    select.value = "gpt-7";
    select.dispatchEvent(new Event("change", { bubbles: true }));
    expect(sent).toEqual([{ kind: "use", provider: "openai", set: { model: "gpt-7" } }]);
  });

  it("connects a provider: a key typed goes once, and a sign-in is asked for where one is needed", () => {
    show(sample("show-providers"));
    settings();
    const head = (title: string) => all(".provider .head").find((e) => e.querySelector(".title")?.textContent === title)!;
    click(head("Claude"));
    expect(text(".provider .set")).toEqual(["not set"]);
    expect(document.activeElement).toBe(one('.provider input[type="password"]'));      // the key it needs, to type in
    const use = () => all(".provider .actions button").find((b) => b.textContent === "Use") as HTMLButtonElement;
    expect(use().disabled).toBe(true);
    const key = one('.provider input[type="password"]') as HTMLInputElement;
    type(key, "sk-test");
    expect(use().disabled).toBe(false);
    click(use());
    expect(key.value).toBe("");
    click(head("ChatGPT plan"));
    click(all(".provider .actions button").find((b) => b.textContent === "Sign in with ChatGPT…")!);
    expect(sent).toEqual([{ kind: "use", provider: "claude", set: { key: "sk-test" } }, sample("event-login")]);
    expect(all(".provider form").length).toBe(1);                       // one provider's fields open at a time
  });

  it("updates Kalino, and says so while the update is under way", () => {
    show(sample("show-providers"));
    settings();
    const item = () => document.querySelector(".item.update") as HTMLButtonElement;
    click(item());
    expect(sent).toEqual([sample("event-update")]);
    expect(item().querySelector(".value")?.textContent).toBe("0.2.6");              // this version, beside it
    show(sample("show-providers-updating"));
    expect(item().querySelector(".grow")?.textContent).toBe("Checking for updates…");
    expect(item().disabled).toBe(true);
    const ended = (note: string, tone: P.Tone, title: string, pick: boolean) => {
      const s = sample<P.Providers>("show-providers");
      show({ providers: { ...s.providers, update: { ...s.providers.update!, note, tone, title, pick } } });
    };
    ended("Kalino 0.2.6 is up to date", "ok", "Up to date", false);
    expect(item().querySelector(".grow")?.textContent).toBe("Up to date");            // nothing more to do: grey
    expect(item().disabled).toBe(true);
    ended("Kalino could not be updated: no network", "error", "Check for updates", true);
    expect(item().disabled).toBe(false);                                               // try again, told why not
    expect(item().closest(".setting")?.querySelector(".note")?.textContent).toBe("Kalino could not be updated: no network");
  });

  it("marks the settings with a dot while a newer Kalino is out, its row naming it, and one click updates", () => {
    const mark = () => all('button[aria-label="Settings"] .mark');
    show(sample("show-providers"));
    expect(mark()).toEqual([]);
    show(sample("show-providers-newer"));                     // the daily look saw a later version
    expect(mark().length).toBe(1);
    settings();
    expect(all("header .mark")).toEqual([]);                  // in the settings the row says it
    const item = document.querySelector(".item.update") as HTMLButtonElement;
    expect(item.querySelector(".grow")?.textContent).toBe("Update to 0.3.0");
    expect(item.querySelector(".fresh")).not.toBeNull();                               // and its own dot
    expect(item.closest(".setting")?.querySelector(".note")).toBeNull();
    click(item);
    expect(sent).toEqual([sample("event-update")]);
    show(sample("show-providers-updating"));
    click(button("Back"));
    expect(mark()).toEqual([]);                               // under way: no dot
    show(sample("show-providers"));
    expect(mark()).toEqual([]);
  });

  it("looks at the releases by itself as the core's setting says, a switch among the general ones", () => {
    show(sample("show-providers"));
    show(sample("show-config"));
    settings();
    const look = () => all('[role="switch"]').find((b) => b.textContent?.trim() === "Check for updates automatically")!;
    expect(look().getAttribute("aria-checked")).toBe("true");
    expect(look().closest(".general")?.parentElement?.querySelector("h2")?.textContent).toBe("General");
    expect(look().closest(".setting")?.querySelector(".note")).toBeNull();
    click(look());
    expect(sent).toEqual([{ kind: "configure", name: "check_updates", value: false }]);
  });

  it("quits Kalino from the foot of the settings", () => {
    show(sample("show-providers"));
    settings();
    const quit = all(".item").find((e) => e.textContent?.trim() === "Quit Kalino")!;
    expect(all(".item").at(-1 - all(".main .item").length)).toBe(quit);       // the side's last
    click(quit);
    expect(sent).toEqual([sample("host-quit")]);
  });

  it("opens on the conversation when everything is set up", () => {
    show(sample("show-providers"));
    show({ host: { permissions: { missing: [] } } });
    show({ download: { ...sample<P.Download>("show-download-running").download, done: 1, total: 1, state: "done" } });
    expect(all(".guide")).toEqual([]);
    expect(all("textarea").length).toBe(1);
  });

  it("hears the user or not from the microphone in its head, as the app says", () => {
    show(sample("app-listening"));
    expect(one("header .lit")).toBe(button("Stop listening"));
    click(button("Stop listening"));
    expect(sent).toEqual([{ kind: "listen", on: false }]);                  // the app says when it has stopped
    show({ host: { listening: false } });
    expect(all("header .lit")).toEqual([]);
    click(button("Start listening"));
    expect(sent.at(-1)).toEqual(sample("host-listen"));
  });

  it("stops hearing all the time from its microphone: the microphone and the switch both off, as the app says", () => {
    show(sample("show-providers"));
    show(sample("app-always"));                               // heard all the time: listening is shown as given
    expect(one("header .lit")).toBe(button("Stop listening"));
    click(button("Stop listening"));
    expect(sent).toEqual([{ kind: "listen", on: false }]);
    expect(one("header .lit")).toBe(button("Stop listening"));     // nothing changes before the app says it has
    show({ host: { listening: false, always: false } });
    expect(all("header .lit")).toEqual([]);
    show(sample("show-config"));
    settings();
    expect(alwaysSwitch().getAttribute("aria-checked")).toBe("true");          // the setting the core keeps
  });

  it("opens the settings large, from the small panel, and goes back small to the conversation", () => {
    click(button("Settings"));
    expect(sent).toEqual([{ kind: "layout", as: "window" }]);
    click(button("Back"));
    expect(sent.at(-1)).toEqual({ kind: "layout", as: "panel" });
    click(button("Large window"));                               // large by the user's own choice: it stays large
    sent.length = 0;
    click(button("Settings"));
    click(button("Back"));
    expect(sent).toEqual([]);
  });

  it("hears the user all the time or not as the core's settings say, and shows the app's shortcut", () => {
    show(sample("show-providers"));
    show(sample("app-listening"));
    settings();
    expect(all('[role="switch"]')).toEqual([]);                  // no settings before the core sends them
    const config = sample<P.Config>("show-config");
    show(config);
    const always = alwaysSwitch;
    expect(always().getAttribute("aria-checked")).toBe("true");
    expect(text(".value")).toContain("Right Command");          // the shortcut by the app's names for its keys
    const shortcut = () => all(".item").find((i) => i.textContent?.includes("Listening shortcut"))!;
    const push = (label: string) => [...shortcut().querySelectorAll<HTMLElement>("button")]
      .find((b) => b.textContent?.trim() === label);
    expect(push("Default")).toBeUndefined();                    // at its default: nothing to put back
    click(push("Change")!);
    expect(sent).toEqual([sample("host-shortcut")]);            // the app takes the next key pressed
    expect(shortcut().querySelector(".value")?.textContent).toBe("Press a new shortcut");
    show({ host: { keys: "F9" } });
    expect(shortcut().querySelector(".value")?.textContent).toBe("F9");      // the key it took, once it says
    sent.length = 0;
    window.dispatchEvent(new KeyboardEvent("keydown", { code: "F9" }));
    expect(sent).toEqual([{ kind: "key", code: "F9", down: true }]);        // keys pressed in the window, to the app
    click(push("Change")!);
    window.dispatchEvent(new KeyboardEvent("keyup", { key: "Escape" }));
    flushSync();
    expect(shortcut().querySelector(".value")?.textContent, "a key that changed nothing: as it was").toBe("F9");
    show({ config: config.config.map((i) => (i.name === "listen_key" ? { ...i, value: [101] } : i)) });
    sent.length = 0;
    click(push("Default")!);
    expect(sent).toEqual([{ kind: "configure", name: "listen_key", reset: true }]);
    show(config);
    sent.length = 0;
    show({ host: { keys: "" } });
    expect(text(".item .grow")).not.toContain("Listening shortcut");       // an app that watches no keys: no shortcut listed
    show(sample("app-listening"));
    click(always());
    expect(sent).toEqual([{ kind: "configure", name: "always_listen", value: false }]);
    expect(always().getAttribute("aria-checked")).toBe("true");     // nothing changes before the core says it has
    show({ config: config.config.map((i) => (i.name === "always_listen" ? { ...i, value: false } : i)) });
    expect(always().getAttribute("aria-checked")).toBe("false");
  });

  it("sets the other settings as the core sends them: a choice, a folder, and says a refusal under it", () => {
    show(sample("show-config"));
    settings();
    const effort = 'select[aria-label="Thinking level"]';
    expect(all(effort)).toEqual([]);                            // with the model in use, once the core says which
    expect(text("h2")).toEqual(expect.arrayContaining(["General", "Voice", "Storage"]));
    show(sample("show-providers"));
    const levels = one(effort) as HTMLSelectElement;
    expect([...levels.options].map((o) => o.text)).toEqual(["High", "Medium", "Low"]);   // as the core names them
    expect(levels.value).toBe("low");
    expect(text(".popup .name")).toEqual(expect.arrayContaining(["Low", "30"]));   // drawn as text, as wide as it is
    levels.value = "xhigh";
    levels.dispatchEvent(new Event("change", { bubbles: true }));
    flushSync();
    expect(sent.at(-1)).toEqual({ kind: "configure", name: "effort", value: "xhigh" });
    click(all("button").find((b) => b.textContent?.trim() === "Change")!);    // the system's chooser, at the folder now
    expect(sent.at(-1)).toEqual(sample("host-folder"));
    expect(all("input")).toEqual([]);
    show(sample("show-config-refused"));
    expect(text(".note")).toContain("The folder /proc/x cannot be written, so the records stay where they were");
  });
});

describe("the core the app started", () => {
  const down = sample<P.HostMessage>("app-core");

  it("is said not connected in the head, where the state goes, while it does not run", () => {
    show(sample("show-state-acting"));
    expect(text("header .status")).toEqual(["Acting"]);
    show(down);
    expect(text("header .status")).toEqual(["Not connected"]);
    expect(all("header .label")).toEqual([]);
    show({ host: { core: { running: true, lines: [] } } });
    expect(text("header .status")).toEqual(["Acting"]);
  });

  it("leaves its last lines in the settings' details, newest last, and says nothing of it while it runs", () => {
    settings();
    expect(text(".settings h2")).not.toContain("Details");                  // nothing said of a core yet
    show(down);
    expect(one(".settings pre").textContent).toBe(down.host.core?.lines.join("\n"));
    show({ host: { core: { running: false, lines: [] } } });
    expect(text(".settings .quiet")).toEqual(["Not connected"]);
    show({ host: { core: { running: true, lines: [] } } });
    expect(all(".settings pre")).toEqual([]);
    expect(text(".settings h2")).not.toContain("Details");
  });
});

describe("a start from a terminal", () => {
  const running = sample<P.Download>("show-download-running");

  it("opens on the conversation as its voice models come down, and the guide only from the settings", () => {
    show({ host: { permissions: { missing: [] }, listening: true, always: false } });   // no core: the app started none
    show(running);
    show({ download: { ...running.download, done: running.download.total, state: "done" } });
    show(sample("show-providers"));
    show(sample("show-chat-note"));
    expect(all(".guide")).toEqual([]);
    expect(all("textarea").length).toBe(1);
    show(sample("show-download-failed"));                       // they did not come: tried again from the settings
    expect(all(".guide")).toEqual([]);
    settings();
    click(all(".item").find((e) => e.textContent?.includes("Finish setup"))!);
    expect(text(".guide h2")).toEqual(["Downloading voice models"]);
    click(all("button").find((b) => b.textContent?.trim() === "Try again")!);
    expect(sent.at(-1)).toEqual(sample("event-retry"));
  });
});

describe("the first start's guide", () => {
  const ready = sample<P.Providers>("show-providers").providers;
  const first: P.Status = { ...ready, use: "", name: "", models: [] };
  const running = sample<P.Download>("show-download-running");
  const head = (title: string) => all(".provider .head").find((e) => e.querySelector(".title")?.textContent === title)!;
  const labelled = (words: string) => all("button").find((b) => b.textContent?.trim() === words) as HTMLButtonElement;

  beforeEach(() => show({ host: { core: { running: true, lines: [] } } }));      // the app the user opened runs it

  it("connects a model: a way, a provider, its key, and on once the core says it is ready", () => {
    show({ providers: first });
    expect(text(".guide h2")).toEqual(["Connect a model"]);
    expect(sent).toEqual([{ kind: "layout", as: "panel" }]);                // the window shows for the guide
    sent.length = 0;
    expect(text(".guide .item .title")).toEqual(["ChatGPT account", "API", "Self-hosted"]);
    click(all(".guide .item").find((e) => e.textContent?.includes("API"))!);
    expect(text(".provider .head .title")).toEqual(["Claude", "DeepSeek", "Gemini", "OpenAI"]);
    click(head("Claude"));
    type(one('.provider input[type="password"]') as HTMLInputElement, "sk-test");
    click(labelled("Use"));
    expect(sent).toEqual([{ kind: "use", provider: "claude", set: { key: "sk-test" } }]);
    expect(text(".guide h2")).toEqual(["Connect a model"]);                  // until the core says so
    const claude = { ...first.groups[1].providers[0], ready: true, needs: [], detail: "" };
    show({ providers: { ...first, use: "claude", name: "Claude claude-haiku-5-5",
                        groups: first.groups.map((g, i) => (i === 1 ? { ...g, providers: [claude, ...g.providers.slice(1)] } : g)) } });
    expect(text(".guide h2")).toEqual(["Done"]);
    click(labelled("Start"));
    expect(all(".guide")).toEqual([]);
    expect(all("textarea").length).toBe(1);
  });

  it("opens the one provider of a way, and signs in where it needs that", () => {
    show({ providers: first });
    sent.length = 0;
    click(all(".guide .item").find((e) => e.textContent?.includes("ChatGPT account"))!);
    click(labelled("Sign in with ChatGPT…"));
    expect(sent).toEqual([sample("event-login")]);
    click(one(".other"));
    expect(text(".guide .item .title")).toEqual(["ChatGPT account", "API", "Self-hosted"]);
  });

  it("signs out of the ChatGPT plan once signed in, and offers it only then", () => {
    const providers = sample<P.Show & { providers: P.Status }>("show-providers").providers;
    const plan = (signed: boolean) => ({ providers: { ...providers, groups: providers.groups.map((g) => ({ ...g,
      providers: g.providers.map((p) => (p.id === "chatgpt"
        ? { ...p, needs: signed ? [] : ["login"], ready: signed, detail: signed ? "Signed in" : p.detail } : p)) })) } });
    show(plan(false));
    settings();
    click(all(".provider").find((p) => p.textContent?.includes("ChatGPT plan"))!.querySelector(".more")!);
    expect(all(".provider .actions button").map((b) => b.textContent)).not.toContain("Sign out");
    show(plan(true));
    click(all(".provider .actions button").find((b) => b.textContent === "Sign out")!);
    expect(sent).toEqual([sample("event-logout")]);
  });

  it("asks for each permission still missing, and goes on once the app says they are given", () => {
    show(sample("show-providers"));
    show(sample("app-permissions"));
    sent.length = 0;
    expect(text(".guide h2")).toEqual(["Grant permissions"]);
    expect(text(".guide .item .title")).toEqual(["Screen Recording", "Input Monitoring"]);
    click(all(".guide .item").find((e) => e.textContent?.includes("Screen Recording"))!.querySelector("button")!);
    expect(sent).toEqual([sample("host-permissions")]);
    show({ host: { permissions: { missing: ["input"] } } });
    expect(text(".guide .item .title")).toEqual(["Input Monitoring"]);
    show({ host: { permissions: { missing: [] } } });
    expect(text(".guide h2")).toEqual(["Done"]);
  });

  it("shows the voice models coming down, why they did not come, and tries again", () => {
    show(sample("show-providers"));
    show(running);
    sent.length = 0;
    expect(text(".guide h2")).toEqual(["Downloading voice models"]);
    expect(text(".download .detail")).toEqual(["300 / 938 MB"]);
    expect(one(".bar").getAttribute("aria-valuenow")).toBe("32");
    show(sample("show-download-failed"));
    expect(text(".download .said")).toEqual(["huggingface.co and hf-mirror.com did not answer"]);
    click(labelled("Try again"));
    expect(sent).toEqual([sample("event-retry")]);
    expect(labelled("Try again").disabled).toBe(true);                      // until the core says more
    show({ download: { ...running.download, done: 0 } });
    expect(labelled("Try again")).toBeUndefined();
    show({ download: { ...running.download, done: running.download.total, state: "done" } });
    expect(text(".guide h2")).toEqual(["Done"]);
  });

  it("goes straight to the conversation on Later, and opens again only from the settings", () => {
    show({ providers: first });
    click(one(".later button"));
    expect(all(".guide")).toEqual([]);
    show(sample("app-permissions"));
    expect(all(".guide")).toEqual([]);                                       // closed for this session
    settings();
    click(all(".item").find((e) => e.textContent?.includes("Finish setup"))!);
    expect(text(".guide h2")).toEqual(["Connect a model"]);
  });

  it("on Later with no way of hearing picked, takes this computer's, so the start goes on", () => {
    const speech = { use: "", providers: ready.speech!.providers };
    show({ providers: { ...first, speech } });
    sent.length = 0;
    click(one(".later button"));
    expect(sent).toEqual([{ kind: "use", provider: speech.providers[0].id, set: {} }]);
    show({ providers: { ...first, speech: { ...speech, use: speech.providers[0].id } } });
    sent.length = 0;
    settings();
    click(all(".item").find((e) => e.textContent?.includes("Finish setup"))!);
    click(one(".later button"));
    expect(sent.filter((e) => (e as { kind: string }).kind === "use")).toEqual([]);   // picked already: kept
  });

  it("says it is done once all is set, and nothing more", () => {
    show({ providers: first });
    show(sample("app-listening"));
    show(sample("show-providers"));
    expect(text(".guide h2")).toEqual(["Done"]);
    expect(text(".guide p")).toEqual([]);
  });
});

