// What the island shows: the words heard, the model at work, its replies.
import { describe, expect, it } from "vitest";
import type * as P from "../../client/ui/src/gen/protocol";
import { DONE_FOR, HEARD_FOR, HELLO_FOR, hearing, phase, readFor, THINK_FOR, type Seen } from "../../client/ui/src/island";

const state = (s: P.State["state"], label = ""): P.State => ({ state: s, status: s, label });
const seen = (s: Partial<Seen>): Seen => ({
  listening: true, state: null, stateAt: 0, caption: "", captionAt: 0, userAt: 0, reply: "", replyAt: 0, helloAt: -100,
  now: 100, ...s,
});

describe("the island", () => {
  it("greets the user as it comes up, unless something else is under way", () => {
    expect(phase(seen({ helloAt: 98 }))).toBe("hello");
    expect(phase(seen({ helloAt: 100 - HELLO_FOR }))).toBe("on");                         // for a few seconds
    expect(phase(seen({ helloAt: 98, caption: "open", captionAt: 99 }))).toBe("on");      // the user's words first
    expect(phase(seen({ helloAt: 98, state: state("Acting", "Click Save"), stateAt: 99 }))).toBe("acting");
  });

  it("shows the words heard beside the step under way", () => {
    const acting = seen({ state: state("Acting", "Click Save"), stateAt: 90, caption: "stop", captionAt: 99 });
    expect([phase(acting), hearing(acting)]).toEqual(["acting", true]);
    expect(hearing({ ...acting, captionAt: 100 - HEARD_FOR })).toBe(false);
    expect(phase(seen({ caption: "hello", captionAt: 99 }))).toBe("on");
  });

  it("shows the model at work between the user's words and its answer", () => {
    expect(phase(seen({ state: state("Listening"), stateAt: 90, userAt: 97 }))).toBe("thinking");
    expect(phase(seen({ state: state("Listening"), stateAt: 98, userAt: 97 }))).toBe("on");
    expect(phase(seen({ state: state("Listening"), stateAt: 80, userAt: 100 - THINK_FOR }))).toBe("on");
  });

  it("shows a reply long enough to read it, a task done with its tick", () => {
    const reply = "Opened the paper, two questions are left.";
    expect(phase(seen({ state: state("Listening"), stateAt: 97, userAt: 95, reply, replyAt: 97 }))).toBe("replied");
    expect(phase(seen({ state: state("Done"), stateAt: 97, userAt: 95, reply, replyAt: 97 }))).toBe("done");
    expect(phase(seen({ state: state("Listening"), stateAt: 80, reply, replyAt: 99 - readFor(reply) }))).toBe("on");
    expect(readFor("好")).toBe(DONE_FOR);
    expect(readFor("字".repeat(60))).toBe(10);
    expect(readFor("字".repeat(600))).toBe(15);
  });
});
