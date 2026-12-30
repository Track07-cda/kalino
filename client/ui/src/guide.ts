// The first start, step by step: how the user is heard (speech recognition on this computer, or an API), a model to
// think with, the permissions the app still lacks, the voice models coming down (what the way picked needs; nothing
// before it is picked), and then the conversation. A step is done once what it needs is there, as the core and the app say; the guide
// shows the first step not done.
import type * as P from "./gen/protocol";
import { tr } from "./host";
import { modelReady } from "./settings";

export type Step = "speech" | "model" | "permissions" | "voice" | "done";
export type Transfer = P.Download["download"];

/** What the window knows of the setup: the core's providers and the permissions the app says are missing (each null
 *  until said), and each voice model's download as last shown. */
export interface Setup {
  status: P.Status | null;
  missing: P.Permission[] | null;
  downloads: Transfer[];
}

function coming(downloads: Transfer[]): boolean {
  return downloads.some((d) => d.state !== "done");
}

/** Whether the way the user is heard is picked and has all it needs (a speech API's key): the core says the one in
 *  use, none until the user picks one (a core that offers no ways of hearing has none to pick). */
export function speechPicked(status: P.Status): boolean {
  const speech = status.speech;
  return !speech || speech.providers.some((p) => p.id === speech.use && p.ready);
}

/** What Later sends: a start still waiting for a way of hearing (none picked, or the one picked still wanting its key)
 *  takes the first, this computer's; null where none is wanting, or the core has said nothing yet. */
export function laterUse(status: P.Status | null): P.Use | null {
  const speech = status?.speech;
  if (!status || !speech || speechPicked(status) || !speech.providers.length) {
    return null;
  }
  return { kind: "use", provider: speech.providers[0].id, set: {} };
}

/** Whether there is something to set up: speech recognition not picked or no model ready (once the core has said), a
 *  permission missing, a voice model still coming down or failed. */
export function due(s: Setup): boolean {
  return (s.status !== null && (!speechPicked(s.status) || !modelReady(s.status))) || !!s.missing?.length
    || coming(s.downloads);
}

/** The step to show: the first one not done, in order (the model's until the core has said how things stand); done
 *  once all are. */
export function step(s: Setup): Step {
  if (s.status && !speechPicked(s.status)) {
    return "speech";
  }
  if (!s.status || !modelReady(s.status)) {
    return "model";
  }
  if (s.missing?.length) {
    return "permissions";
  }
  return coming(s.downloads) ? "voice" : "done";
}

/** Each permission's name, as System Settings gives it. */
export const PERMISSIONS: Record<P.Permission, () => { name: string }> = {
  screen: () => ({ name: tr("Screen Recording") }),
  accessibility: () => ({ name: tr("Accessibility") }),
  input: () => ({ name: tr("Input Monitoring") }),
  microphone: () => ({ name: tr("Microphone") }),
};

/** How far a download has come: the part done, and in megabytes. */
export function progress(d: Transfer): { part: number; text: string } {
  const mb = (bytes: number) => String(Math.round(bytes / 1048576));
  if (d.total > 0) {
    return { part: Math.min(1, d.done / d.total), text: tr("{done} / {total} MB", { done: mb(d.done), total: mb(d.total) }) };
  }
  return { part: 0, text: tr("{done} MB", { done: mb(d.done) }) };
}
