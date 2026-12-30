// The user's words as the conversation shows them, the same on every platform, whose window is this page (what the
// agents keep for a page is tested against the same cases): one stretch of talk in one line, rewritten as more words
// come, however many pieces the recognizer cut it into (each piece comes with a key of its own, its words so far again
// with each word more it hears). Anything else in the conversation (the assistant's reply, how things stand) ends the
// stretch: the user's words after it go in a new line, and the words of a piece that the lines above already show stay
// there, the new line taking only the rest.

/** What comes off the start of the rest of a piece: spaces and the punctuation it was cut at. */
const EDGE = /^[\s\p{P}]+/u;

/** Whether a character is Chinese, Japanese or Korean, a full-width form, or their punctuation. */
export function wide(c: string | undefined): boolean {
  const v = c?.codePointAt(0);
  if (v === undefined) {
    return false;
  }
  return [[0x1100, 0x11ff], [0x2e80, 0x9fff], [0xac00, 0xd7af], [0xf900, 0xfaff], [0xfe30, 0xfe4f], [0xff00, 0xffef],
          [0x20000, 0x3ffff]].some(([from, to]) => v >= from && v <= to);
}

/** Pieces of talk one after the other: a space between two, none where the end of one or the start of the next is
 *  Chinese, Japanese or Korean (their own punctuation included). */
export function joined(parts: string[]): string {
  let out = "";
  for (const p of parts) {
    if (!p) {
      continue;
    }
    if (out && !wide([...out].at(-1)) && !wide([...p][0])) {
      out += " ";
    }
    out += p;
  }
  return out;
}

export class Transcript {
  private heard = new Map<string, string>();     // each piece's words heard so far, by key
  private before = new Map<string, string>();    // ...and those of them shown in lines above the last
  private pieces: { key: string; words: string }[] = [];     // the last line's, while it is the user's

  /** Something other than the user's words came in the conversation: the stretch of talk is over. */
  broken(): void {
    this.pieces = [];
  }

  /** A piece's words so far (`key` empty: a piece that comes once): the text of the line they go in, and whether that
   *  is the last line, rewritten, or a new one under it; null when there is nothing new to show. */
  hear(text: string, key: string): { text: string; last: boolean } | null {
    const at = key ? this.pieces.findIndex((p) => p.key === key) : -1;
    if (key) {
      const said = this.heard.get(key);
      if (at < 0 && said !== undefined) {
        this.before.set(key, said);
      }
      this.heard.set(key, text);
    }
    const earlier = key ? this.before.get(key) ?? "" : "";
    const words = !earlier || !text.startsWith(earlier) ? text : text.slice(earlier.length).replace(EDGE, "");
    if (!words) {
      return null;
    }
    const last = this.pieces.length > 0;
    if (at >= 0) {
      this.pieces[at].words = words;
    } else {
      this.pieces.push({ key, words });
    }
    return { text: joined(this.pieces.map((p) => p.words)), last };
  }
}
