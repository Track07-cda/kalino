// The conversation the window shows, from the lines the core sends (protocol/samples: show-chat-*): the user's stretch
// of talk in one bubble, rewritten as more words come, until the assistant or a note comes between; a line sent again
// with its key rewritten where it is; notes in their tone.
import { describe, expect, it } from "vitest";
import { Conversation, MOST } from "../../client/ui/src/conversation";
import type * as P from "../../client/ui/src/gen/protocol";
import { sample } from "./protocol";

const user = sample<P.Chat>("show-chat-user").chat;
const reply = sample<P.Chat>("show-chat-assistant").chat;
const note = sample<P.Chat>("show-chat-note").chat;

/** Each row as who, its words (and detail, and tone, where there are some). */
function shown(c: Conversation): string[] {
  return c.rows.map((r) => [r.who, r.text, r.detail, r.tone].filter(Boolean).join(" | "));
}

/** The words of a line as they come: one more word each time. */
function growing(line: P.Line): P.Line[] {
  const words = line.text.split(" ");
  return words.map((_, i) => ({ ...line, text: words.slice(0, i + 1).join(" ") }));
}

describe("the conversation", () => {
  it("keeps the user's stretch of talk in one bubble, rewritten as more words come", () => {
    const c = new Conversation();
    const ids = growing(user).map((l) => (c.add(l), c.rows[0].id));
    expect(shown(c)).toEqual([`user | ${user.text}`]);
    expect(new Set(ids).size).toBe(1);
    c.add({ who: "user", text: "and then the notes", key: "u2" });       // another piece of the same stretch
    expect(shown(c)).toEqual([`user | ${user.text} and then the notes`]);
  });

  it("ends the stretch when the assistant or a note comes between, a piece heard further staying in its line", () => {
    const c = new Conversation();
    c.add(user);
    c.add(reply);
    c.add({ ...user, text: `${user.text}, now`, key: user.key });        // the same piece, heard further
    c.add(note);
    c.add({ who: "user", text: "thanks", key: "u2" });
    expect(shown(c)).toEqual([`user | ${user.text}, now`, `assistant | ${reply.text} | ${reply.detail}`,
                              `note | ${note.text} | ${note.tone}`, "user | thanks"]);
  });

  it("rewrites a line sent again with its key where it is, its place kept", () => {
    const c = new Conversation();
    const [first] = growing(reply);
    c.add({ ...first, detail: undefined });
    const id = c.rows[0].id;
    c.add({ who: "user", text: "and the notes", key: "u9" });
    c.add(reply);
    expect(shown(c)).toEqual([`assistant | ${reply.text} | ${reply.detail}`, "user | and the notes"]);
    expect(c.rows[0].id).toBe(id);
    c.add({ who: "user", text: "and the notes app", key: "u9" });       // a rewrite above does not end the stretch
    expect(shown(c)).toEqual([`assistant | ${reply.text} | ${reply.detail}`, "user | and the notes app"]);
  });

  it("takes nothing from a line with no words", () => {
    const c = new Conversation();
    expect(c.add({ who: "note", text: "" })).toBe(false);
    expect(c.add({ who: "user", text: "", key: "u1" })).toBe(false);
    expect(c.rows).toEqual([]);
  });

  it("rewrites a keyed line where it is and starts a new line for talk after it", () => {
    const c = new Conversation();
    expect(c.add({ who: "user", text: "open", key: "u1" })).toBe(true);
    expect(c.add({ who: "user", text: "open the browser", key: "u1" })).toBe(true);
    expect(c.add({ who: "assistant", text: "Writing", key: "r1" })).toBe(true);
    expect(c.add({ who: "note", text: "Paused", tone: "wait" })).toBe(true);
    expect(c.add({ who: "assistant", text: "Opened Edge", detail: "click", key: "r1" })).toBe(true);
    expect(c.add({ who: "user", text: "thanks", key: "u2" })).toBe(true);
    expect(shown(c)).toEqual(["user | open the browser", "assistant | Opened Edge | click", "note | Paused | wait",
                              "user | thanks"]);
  });

  it("keeps only the latest lines, and their keys still find them", () => {
    const c = new Conversation();
    c.add({ who: "assistant", text: "first", key: "old" });
    for (let i = 0; i < MOST; i++) {
      c.add({ who: "note", text: `n${i}` });
    }
    c.add({ who: "assistant", text: "late", key: "new" });
    c.add({ who: "assistant", text: "later", key: "new" });
    expect(c.rows.length).toBeLessThanOrEqual(MOST);
    expect(c.rows.at(-1)?.text).toBe("later");
    c.add({ who: "assistant", text: "again", key: "old" });             // its line is gone: a new one
    expect(c.rows.at(-1)?.text).toBe("again");
    expect(new Set(c.rows.map((r) => r.id)).size).toBe(c.rows.length);
  });
});
