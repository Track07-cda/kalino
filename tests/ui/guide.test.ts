// The first start's guide, from what the core and the app say (protocol/samples): when it is due, which step it shows
// (how the user is heard first), the permissions named as the Mac names them, and how far a voice model has come.
import { describe, expect, it } from "vitest";
import type * as P from "../../client/ui/src/gen/protocol";
import { due, laterUse, PERMISSIONS, progress, step, type Setup } from "../../client/ui/src/guide";
import { sample, wrong } from "./protocol";

const ready = sample<P.Providers>("show-providers").providers;
const first: P.Status = { ...ready, use: "", name: "", models: [] };
const speech = ready.speech!;
const unheard: P.Status = { ...ready, speech: { ...speech, use: "" } };                  // no way of hearing picked
const keyless: P.Status = { ...ready, speech: { ...speech, use: "soniox" } };            // an API with no key yet
const missing = sample<P.HostMessage>("app-permissions").host.permissions?.missing ?? [];
const running = sample<P.Download>("show-download-running").download;
const failed = sample<P.Download>("show-download-failed").download;
const done: P.Download["download"] = { ...running, done: running.total, state: "done" };

function setup(s: Partial<Setup>): Setup {
  return { status: ready, missing: [], downloads: [], ...s };
}

describe("the guide", () => {
  it("leaves a start waiting for a way of hearing with this computer's when Later is pressed", () => {
    const local = { kind: "use", provider: speech.providers[0].id, set: {} };
    expect(laterUse(unheard)).toEqual(local);
    expect(laterUse(keyless)).toEqual(local);                                     // picked, its key gone (logout)
    expect(laterUse(ready)).toBeNull();
    expect(laterUse(null)).toBeNull();                                            // nothing said yet
  });

  it("is due while no model is ready, a permission is missing or a voice model is still to come", () => {
    expect(due(setup({}))).toBe(false);
    expect(due(setup({ status: null, missing: null }))).toBe(false);                  // nothing said yet
    expect(due(setup({ status: first }))).toBe(true);
    expect(due(setup({ status: { ...ready, use: "claude" } }))).toBe(true);           // in use, not ready
    expect(due(setup({ missing }))).toBe(true);
    expect(due(setup({ downloads: [running] }))).toBe(true);
    expect(due(setup({ downloads: [failed] }))).toBe(true);
    expect(due(setup({ downloads: [done] }))).toBe(false);
    expect(due(setup({ status: unheard }))).toBe(true);
    expect(due(setup({ status: keyless }))).toBe(true);
    expect(due(setup({ status: { ...ready, speech: undefined } }))).toBe(false);       // a core with no ways to pick
  });

  it("asks how the user is heard first, before the model and before anything is fetched", () => {
    expect(step(setup({ status: { ...first, speech: { ...speech, use: "" } }, missing }))).toBe("speech");
    expect(step(setup({ status: keyless }))).toBe("speech");
    expect(step(setup({ status: first }))).toBe("model");
  });

  it("shows the first step not done, in order, and done once all are", () => {
    expect(step(setup({ status: null, missing, downloads: [failed] }))).toBe("model");
    expect(step(setup({ status: first, missing, downloads: [failed] }))).toBe("model");
    expect(step(setup({ missing, downloads: [failed] }))).toBe("permissions");
    expect(step(setup({ downloads: [failed] }))).toBe("voice");
    expect(step(setup({ downloads: [done] }))).toBe("done");
    expect(step(setup({ missing: null }))).toBe("done");
  });

  it("names every permission the schema knows", () => {
    expect(wrong("permission", Object.keys(PERMISSIONS)[0])).toEqual([]);
    expect(Object.keys(PERMISSIONS).every((p) => !wrong("permission", p).length)).toBe(true);
    expect(Object.keys(PERMISSIONS).length).toBe(4);
    expect(PERMISSIONS.screen()).toEqual({ name: "Screen Recording" });
    expect(PERMISSIONS.microphone()).toEqual({ name: "Microphone" });
  });

  it("says how far a voice model has come, in megabytes", () => {
    expect(progress(running)).toEqual({ part: running.done / running.total, text: "300 / 938 MB" });
    expect(progress(done).part).toBe(1);
    expect(progress({ ...running, total: 0 })).toEqual({ part: 0, text: "300 MB" });
  });
});
