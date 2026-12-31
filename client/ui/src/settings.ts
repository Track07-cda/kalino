// The settings drawn from what the core says of its providers ({"providers": status}) and what each choice sends: the
// model in use, the ChatGPT account and the last word on what happened; picking a model; each kind of provider with its
// providers, their fields and a way to use each (signing in first where it needs that); and Kalino's update. What the
// user types goes to the core once (a secret is never shown again: the core says only whether one is set). The core
// alone knows which providers there are and what each needs. Kalino's other settings come as the core keeps them
// ({"config": items}), each drawn by its kind and set with configure: the window keeps no list of them.
import type * as P from "./gen/protocol";
import { tr } from "./host";

export type Model = P.Status["models"][number];

/** What the user has typed in a provider's fields and not sent yet, by the fields' names. */
export type Typed = Record<string, string>;

/** A line that says how things stand, in its tone. */
export interface Said {
  text: string;
  tone: P.Tone | "";
}

/** The lines at the top: the model in use (none yet, or that no core has said), the ChatGPT account, the last word
 *  (none where it only names that model again: "Switched to …"). */
export function card(status: P.Status | null): Said[] {
  const name = status?.name ?? "";
  const model = !status ? tr("Model: not connected")
    : name ? tr("Model: {name}", { name }) : tr("Model: ") + tr("not selected");
  const out: Said[] = [{ text: model, tone: status?.use ? "ok" : "wait" }];
  if (status?.account.signed_in) {
    out.push({ text: tr("Signed in to ChatGPT as {email}", { email: status.account.email }), tone: "ok" });
  } else if (status?.account.waiting) {
    out.push({ text: tr("Waiting for sign-in…"), tone: "wait" });
  }
  if (status?.note && !(status.use && name && status.tone === "ok" && status.note.includes(name))) {
    out.push({ text: status.note, tone: status.tone });
  }
  return out;
}

/** A provider's models listed one to a row up to this many; more are picked from a pop-up (an API that serves dozens). */
export const LISTED = 6;

/** The models to pick from, under a heading for each provider: the providers in the order the settings list them, so
 *  that picking one moves nothing; each one's models as the core lists them. */
export function shelves(status: P.Status): { provider: string; title: string; models: Model[] }[] {
  const out: { provider: string; title: string; models: Model[] }[] = [];
  for (const m of status.models) {
    const last = out.at(-1);
    if (last?.provider === m.provider) {
      last.models.push(m);
    } else {
      out.push({ provider: m.provider, title: m.title || m.provider, models: [m] });
    }
  }
  const order = status.groups.flatMap((g) => g.providers.map((p) => p.id));
  const at = (id: string) => (order.includes(id) ? order.indexOf(id) : order.length);
  return out.sort((a, b) => at(a.provider) - at(b.provider));      // as the providers are listed, whichever is in use
}

/** Picking a model: the core uses it from the next request on. */
export function pick(m: Model): P.Use {
  return { kind: "use", provider: m.provider, set: { model: m.model } };
}

/** Whether a model is ready to think with: a provider is in use, and it is ready. */
export function modelReady(status: P.Status): boolean {
  return !!status.use && status.groups.some((g) => g.providers.some((p) => p.id === status.use && p.ready));
}

/** Whether a provider has to be signed in to first. */
export function needsLogin(p: P.Provider): boolean {
  return p.needs.includes("login");
}

/** What was typed, as it goes to the core: trimmed; a secret left empty, and any other field left as it is, no
 *  change. */
export function changes(p: P.Provider, typed: Typed): P.Settings {
  const out: P.Settings = {};
  for (const f of p.fields) {
    const v = typed[f.name]?.trim();
    if (v !== undefined && (f.secret ? v !== "" : v !== (f.value ?? ""))) {
      out[f.name] = v;
    }
  }
  return out;
}

/** Whether every field the core says is missing has something typed in it. */
export function complete(p: P.Provider, typed: Typed): boolean {
  const given = changes(p, typed);
  return p.fields.every((f) => !f.missing || !!given[f.name]);
}

/** Use this provider: signed in to first where it needs that; else used with what was typed, once nothing is missing
 *  (null until then). */
export function useIt(p: P.Provider, typed: Typed): P.Login | P.Use | null {
  if (needsLogin(p)) {
    return { kind: "login", provider: p.id };
  }
  return complete(p, typed) ? { kind: "use", provider: p.id, set: changes(p, typed) } : null;
}

/** The window out of the browser's way while the core waits for the ChatGPT sign-in there: minimized (away) as the
 *  waiting starts, shown again (back) as it ends, signed in or not; null while it has not changed. */
export function signingIn(before: P.Status | null, now: P.Status): "away" | "back" | null {
  const was = before?.account.waiting;
  const is = now.account.waiting;
  return was === false && is ? "away" : was && !is ? "back" : null;
}

/** Keep what was typed in a provider's fields; null when nothing changed. */
export function save(p: P.Provider, typed: Typed): P.Set | null {
  const set = changes(p, typed);
  return Object.keys(set).length ? { kind: "set", provider: p.id, set } : null;
}

/** Kalino's update, where the core says it can update it: what the item says, and the event while it can be picked
 *  (none while an update is under way). Null from a core that does not say. */
export function update(status: P.Status | null):
    { text: string; newer: boolean; busy: boolean; event: P.Update | null; version: string; error: string } | null {
  const u = status?.update;
  if (!u) {
    return null;
  }
  const at = { version: u.current, error: u.tone === "error" ? u.note : "", busy: u.busy };
  if (u.busy) {
    return { ...at, text: u.note || tr("Updating…"), newer: false, event: null };
  }
  if (u.version) {
    return { ...at, text: tr("Update to {version}", { version: u.version }), newer: true, event: { kind: "update" } };
  }
  if (u.tone === "ok") {                                   // looked, and this is the newest: nothing more to do here
    return { ...at, text: tr("Up to date"), newer: false, event: null };
  }
  return { ...at, text: tr("Check for updates"), newer: false, event: { kind: "update" } };
}

/** A folder setting's folder chosen in the system's chooser, opened at the one it has: the app sends the folder chosen
 *  to the core (configure). */
export function choose(item: P.Item): P.Folder {
  return { kind: "folder", name: item.name, at: String(item.value ?? "") };
}

/** The shortcut changed in the window: the app takes the next key pressed as the shortcut and sends it to the core. */
export function changeKeys(): P.Shortcut {
  return { kind: "shortcut" };
}

/** A setting set to `value` in the window, or back to its default (null): the event the core keeps it by. */
export function configure(item: P.Item, value: P.Value | null): P.Configure {
  return value === null ? { kind: "configure", name: item.name, reset: true } : { kind: "configure", name: item.name, value };
}

/** Whether the window lists a setting: the shortcut only where its app names the keys it watches (`keys`, the host's:
 *  a Windows agent started without its keyboard hook watches none). */
export function listed(item: P.Item, keys: string): boolean {
  return item.kind !== "keys" || keys !== "";
}

/** What a setting shows as its value: keys by the names its app gives them (the host's), a switch nothing (its switch
 *  shows it), a choice in the user's language, any other as it is. */
export function shown(item: P.Item, keys: string): string {
  switch (item.kind) {
    case "keys":
      return keys;
    case "switch":
      return "";
    case "choice":
      return label(item, item.value as string);
    default:
      return String(item.value);
  }
}

/** A folder by its own name, as the Mac shows one in its settings: the last part of its path. */
export function folderName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;
}

/** A choice's name in the user's language, as the core gives it (the choice itself where it gives none). */
export function label(item: P.Item, choice: string): string {
  return item.labels?.[(item.choices ?? []).indexOf(choice)] ?? choice;
}

/** Whether a setting is at its default, so that putting it back has nothing to do. */
export function atDefault(item: P.Item): boolean {
  return JSON.stringify(item.value) === JSON.stringify(item.default);
}
