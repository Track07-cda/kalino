// How the window marks things: each tone's colour and icon (a note in the conversation, a line in the settings), each
// state's colour (beside the title), the icons there are. The colours themselves are app.css's; here, which goes where.
import type * as P from "./gen/protocol";

export type IconName =
  | "tip" | "ok" | "wait" | "error" | "plain"         // the tones'
  | "settings" | "mic" | "micoff" | "pin" | "back" | "large" | "docked" | "minimize" | "hide"   // the head's
  | "stop" | "new"                                      // under the box to type in
  | "circle" | "update" | "chevron" | "quit" | "updown" | "folder" | "check";   // in the settings

const TEAL = "var(--teal)";
const PALE = "var(--pale)";
const AMBER = "var(--amber)";
const RED = "var(--red)";

/** A tone's colour and icon: how to and done in Kalino's teal, under way in amber, went wrong in red; and plain (no
 *  tone) for how things stand. */
export const TONES: Record<P.Tone | "", { color: string; icon: IconName }> = {
  tip: { color: TEAL, icon: "tip" },
  ok: { color: TEAL, icon: "ok" },
  wait: { color: AMBER, icon: "wait" },
  error: { color: RED, icon: "error" },
  "": { color: PALE, icon: "plain" },
};

/** The colour each state of the run is said in: at work in teal, held in amber, in trouble in red, through or at rest in
 *  grey. */
export const STATES: Record<P.State["state"], string> = {
  Acting: TEAL,
  Choose: TEAL,
  Done: PALE,
  Resumed: PALE,
  "Back online": PALE,
  Paused: AMBER,
  "All paused": AMBER,
  Stuck: RED,
  "Offline, waiting to reconnect": RED,
  Stopped: PALE,
  Listening: PALE,
};

/** The colour of a core that is not running, where the state goes. */
export const DOWN = RED;

/** Whether the run is at rest: no state yet, or the core waiting for a request. The line beside the title then says
 *  nothing (whether the user is heard is the microphone's to show). */
export function idle(s: P.State | null): boolean {
  return !s || s.state === "Listening";
}

/** The states a run stops in until the user speaks again: paused, all paused, stuck. */
const STOPPED: P.State["state"][] = ["Paused", "All paused", "Stuck"];

/** How the run stands as the head shows it: a run that stopped stands as at rest once the user has begun to speak
 *  again (`spoke`: words of a new utterance since the state came), for the head says "Paused" no more while the
 *  microphone takes their next request; what the words come to brings its own state. */
export function standing(s: P.State | null, spoke: boolean): P.State | null {
  return s && spoke && STOPPED.includes(s.state) ? null : s;
}
