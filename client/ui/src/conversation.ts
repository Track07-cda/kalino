// The conversation as the window shows it, from the lines the core sends ({"chat": line}): the user's words in one line
// for one stretch of talk (Transcript), each piece's in the line it began in; anything else ends the stretch. Any other
// line with the key of an earlier one rewrites that one where it is (how far a long reply has come). Every platform's
// window is this page, so these are the rules on each.
import type * as P from "./gen/protocol";
import { Transcript } from "./transcript";

/** Lines kept; past it the oldest quarter goes. */
export const MOST = 2000;

/** A line as the conversation shows it: its place (an id that stays while the line is rewritten), who says it, its
 *  words, what is under them (an assistant's step) and its tone (a note's). */
export interface Row {
  id: number;
  who: P.Line["who"];
  text: string;
  detail: string;
  tone: P.Tone | "";
}

export class Conversation {
  rows: Row[] = [];
  private keyed = new Map<string, number>();      // the id of each line sent with a key, but the user's
  private said = new Map<number, number>();       // the id of each of the user's lines, by its number (Transcript)
  private talk = new Transcript();
  private next = 1;

  /** A line from the core; whether the conversation changed. */
  add(line: P.Line): boolean {
    if (!line.text) {
      return false;
    }
    const key = line.key ?? "";
    const made = { who: line.who, text: line.text, detail: line.detail ?? "", tone: line.tone ?? "" } as const;
    if (made.who === "user") {
      const heard = this.talk.hear(made.text, key);
      if (!heard) {
        return false;
      }
      if (heard.fresh) {
        this.said.set(heard.line, this.next);
        this.rows.push({ ...made, text: heard.text, id: this.next++ });
      } else {
        const at = this.at(this.said.get(heard.line));
        if (at < 0) {
          return false;                          // its line gone with the oldest
        }
        this.rows[at] = { ...made, text: heard.text, id: this.rows[at].id };
      }
    } else {
      const at = this.find(key);
      if (at >= 0) {
        this.rows[at] = { ...made, id: this.rows[at].id };
      } else {
        this.talk.broken();
        this.rows.push({ ...made, id: this.next });
        if (key) {
          this.keyed.set(key, this.next);
        }
        this.next++;
      }
    }
    if (this.rows.length > MOST) {
      this.rows.splice(0, MOST / 4);
    }
    return true;
  }

  /** Where the line sent with `key` is now; -1 for none (no key, or its line gone with the oldest). */
  private find(key: string): number {
    const at = this.at(key ? this.keyed.get(key) : undefined);
    if (at < 0) {
      this.keyed.delete(key);
    }
    return at;
  }

  /** Where the line with this id is now; -1 for none (gone with the oldest). */
  private at(id: number | undefined): number {
    if (id === undefined) {
      return -1;
    }
    for (let i = this.rows.length - 1; i >= 0 && this.rows[i].id >= id; i--) {
      if (this.rows[i].id === id) {
        return i;
      }
    }
    return -1;
  }
}
