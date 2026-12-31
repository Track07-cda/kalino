// The user's words as the conversation shows them, the same on every platform, whose window is this page (what the
// agents keep for a page is tested against the same cases): one stretch of talk in one line, rewritten as more words
// come, however many pieces the recognizer cut it into (each piece comes with a key of its own, its words so far again
// with each word more it hears). Anything else in the conversation (the assistant's reply, how things stand) ends the
// stretch: a piece that begins after it goes in a new line. A piece's words stay in the line it began in, rewritten
// there however many lines came under it since (one request heard across a pause is one line).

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
  private lines: string[][] = [];                // each line's pieces' words, in order
  private where = new Map<string, { line: number; at: number }>();   // each piece's line and place in it, by key
  private open = false;                          // whether the conversation's last line is the user's (the stretch)

  /** Something other than the user's words came in the conversation: the stretch of talk is over. */
  broken(): void {
    this.open = false;
  }

  /** A piece's words so far (`key` empty: a piece that comes once): the text of the line they go in, that line (its
   *  number among the user's lines, from 0) and whether it is new; null when there is nothing new to show. */
  hear(text: string, key: string): { text: string; line: number; fresh: boolean } | null {
    const known = key ? this.where.get(key) : undefined;
    if (known) {
      const words = this.lines[known.line];
      if (words[known.at] === text) {
        return null;
      }
      words[known.at] = text;
      return { text: joined(words), line: known.line, fresh: false };
    }
    if (!text) {
      return null;
    }
    const fresh = !this.open;
    if (fresh) {
      this.lines.push([]);
      this.open = true;
    }
    const line = this.lines.length - 1;
    this.lines[line].push(text);
    if (key) {
      this.where.set(key, { line, at: this.lines[line].length - 1 });
    }
    return { text: joined(this.lines[line]), line, fresh };
  }
}
