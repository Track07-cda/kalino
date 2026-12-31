// What the island shows, from the run's state, the words heard, the replies and whether the user is heard.
import type * as P from "./gen/protocol";
import { tr } from "./host";

export type Phase = "off" | "on" | "hello" | "thinking" | "acting" | "asking" | "stuck" | "replied" | "done";

/** Seconds the words heard stay, and the least a reply stays. */
export const HEARD_FOR = 2.5;
export const DONE_FOR = 5;
/** Seconds the island waits for the model after the user's words. */
export const THINK_FOR = 10;
/** Seconds the island greets the user once it is up. */
export const HELLO_FOR = 5;

export interface Seen {
  listening: boolean;
  state: P.State | null;
  stateAt: number;
  caption: string;
  captionAt: number;
  /** The user's last words, and the model's last reply to them. */
  userAt: number;
  reply: string;
  replyAt: number;
  /** When the island came up, the greeting's start. */
  helloAt: number;
  now: number;
}

/** Whether the run waits for the user's yes (send, delete, pay). */
export function asksYes(state: P.State | null): boolean {
  if (!state || state.state !== "Stuck") {
    return false;
  }
  const lead = tr("Confirm: {why}", { why: "\u0000" }).split("\u0000")[0];
  return !!lead && (state.status.startsWith(lead) || (state.label ?? "").startsWith(lead));
}

/** The question the run waits on, as the core puts it: what it would do, and whether to go ahead. */
export function question(state: P.State | null): string {
  const lead = tr("Confirm: {why}", { why: "\u0000" }).split("\u0000")[0];
  const asked = [state?.label ?? "", state?.status ?? ""].find((t) => !!lead && t.startsWith(lead)) ?? "";
  return tr("{why}: go ahead?", { why: asked.slice(lead.length) });
}

/** Seconds a reply stays: long enough to read. */
export function readFor(text: string): number {
  return Math.min(15, Math.max(DONE_FOR, [...text].length / 6));
}

/** Whether the user's words show: they are still coming. */
export function hearing(s: Seen): boolean {
  return !!s.caption && s.now - s.captionAt < HEARD_FOR;
}

/** What Kalino is at; the user's words show beside it (hearing). */
export function phase(s: Seen): Phase {
  const state = s.state?.state;
  if (state === "Acting" || state === "Choose") {
    return "acting";
  }
  if (state === "Stuck") {
    return asksYes(s.state) ? "asking" : "stuck";
  }
  if (s.userAt > Math.max(s.stateAt, s.replyAt) && s.now - s.userAt < THINK_FOR) {
    return "thinking";
  }
  const reading = s.reply && s.now - s.replyAt < readFor(s.reply);
  if (state === "Done" && (s.now - s.stateAt < DONE_FOR || reading)) {
    return "done";
  }
  if (reading) {
    return "replied";
  }
  if (s.now - s.helloAt < HELLO_FOR && !hearing(s)) {     // just up, and nothing else to show: it says hello
    return "hello";
  }
  return s.listening ? "on" : "off";
}

/** The waves' bar heights for a loudness of 0 to 1. */
export function bars(level: number, n = 5): number[] {
  const shape = [0.55, 0.85, 1, 0.75, 0.5];
  const loud = Math.min(1, Math.max(0.12, level * 1.6));
  return Array.from({ length: n }, (_, i) => Math.round((4 + 12 * loud * shape[i % shape.length]) * 10) / 10);
}
