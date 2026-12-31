<!-- The island (island.ts): its window fits it (fit). Resting the pointer on it opens its card, a click opens the window,
     a press that moves drags it. -->
<script lang="ts">
  import type * as P from "./gen/protocol";
  import { listen, send, tr } from "./host";
  import { bars, hearing, phase, question, type Seen } from "./island";
  import Icon from "./Icon.svelte";
  import Mascot from "./Mascot.svelte";

  let listening = $state(false);
  let level = $state(0);
  let run: P.State | null = $state.raw(null);
  let stateAt = $state(0);
  let caption = $state("");
  let captionAt = $state(0);
  let reply = $state("");
  let replyAt = $state(0);
  let userAt = $state(0);
  let docked = $state(true);
  let notch = $state([0, 0]);
  let open = $state(false);
  let now = $state(Date.now() / 1000);
  let helloAt = $state(Date.now() / 1000);    // the island just came up: it greets the user first
  requestAnimationFrame(() => (helloAt = Date.now() / 1000));     // from its first frame on the screen

  const seconds = () => Date.now() / 1000;
  const seen: Seen = $derived({ listening, state: run, stateAt, caption, captionAt, userAt, reply, replyAt, helloAt, now });
  const shown = $derived(phase(seen));
  const hears = $derived(hearing(seen));
  const waves = $derived(bars(level));
  const notched = $derived(docked && notch[0] > 0);
  const said = $derived(shown !== "off" && shown !== "on");
  const heard = $derived(hears || (shown === "on" && open));
  /** What shows under the top, which keeps its own width: the steps, the words heard, the replies, the card. */
  const joined = $derived(open || hears || (said && shown !== "thinking"));
  /** The top's width: the part under the notch is as wide. */
  let topWidth = $state(0);

  listen((m) => {
    if ("state" in m) {
      run = m;
      stateAt = seconds();
    } else if ("caption" in m) {
      if (m.caption !== caption) {
        caption = m.caption;
        captionAt = seconds();
      }
    } else if ("chat" in m) {
      if (m.chat.who === "user") {
        userAt = m.chat.text ? seconds() : 0;    // no text: the words were dropped (hearing turned off)
        reply = "";                              // a reply belongs to the words before
      } else if (m.chat.who === "assistant" && !m.chat.key) {     // words to the user; a step's line has a key
        reply = m.chat.text;
        replyAt = seconds();
      }
    } else if ("host" in m) {
      const h = m.host;
      listening = h.listening ?? listening;
      level = h.level ?? (listening ? level : 0);
      if (h.island) {
        docked = h.island.docked;
        notch = h.island.notch;
      }
      if (h.over !== undefined) {
        hover(h.over);
      }
    }
    now = seconds();
  });

  // phases that time out (heard, thinking, replies) end on time
  $effect(() => {
    const t = setInterval(() => (now = seconds()), 500);
    return () => clearInterval(t);
  });

  let body: HTMLDivElement | undefined = $state();
  $effect(() => {
    if (!body) {
      return;
    }
    const watch = new ResizeObserver(() => {
      const r = body!.getBoundingClientRect();
      send({ kind: "fit", width: Math.ceil(r.width), height: Math.ceil(r.height) });
    });
    watch.observe(body);
    return () => watch.disconnect();
  });

  /** A press: moved, it drags; released in place, it toggles the card. */
  let pressed: { x: number; y: number } | null = null;
  function press(e: MouseEvent) {
    if (e.button === 0 && !(e.target as HTMLElement).closest("button")) {
      clearTimeout(resting);                   // no card opening under a press
      pressed = { x: e.screenX, y: e.screenY };
    }
  }
  function move(e: MouseEvent) {
    if (pressed && Math.hypot(e.screenX - pressed.x, e.screenY - pressed.y) > 3) {
      pressed = null;
      clearTimeout(resting);
      open = false;
      send({ kind: "drag" });
    }
  }
  function release() {
    if (pressed) {
      open = false;
      send({ kind: "unfold" });
    }
    pressed = null;
  }

  /** The pointer resting on the island opens its card a moment later; leaving it closes it. */
  let resting: ReturnType<typeof setTimeout> | undefined;
  function hover(on: boolean) {
    clearTimeout(resting);
    resting = setTimeout(() => (open = on), on ? 300 : 250);
  }
</script>

{#snippet mascot()}
  <span class={["mascot", shown]}><Mascot width={24}/></span>
{/snippet}

{#snippet wave()}
  <span class="waves" aria-hidden="true">
    {#each waves as h, i (i)}
      <i style:height={`${h}px`}></i>
    {/each}
  </span>
{/snippet}

{#snippet words()}
  <span class="words"><bdi>{caption}</bdi></span>
{/snippet}

{#snippet signal()}
  {#if shown === "thinking" && !hears}
    {@render thinking()}
  {:else if heard || said}
    {@render wave()}
  {/if}
{/snippet}

{#snippet thinking()}
  <span class="dots" aria-label={tr("Thinking")}><i></i><i></i><i></i></span>
{/snippet}

{#snippet saying(inCard: boolean)}
  {#if shown === "thinking"}
    {@render thinking()}
  {:else if shown === "hello"}
    <span class="said hello">{tr("I'm Kalino. Welcome.")}</span>
  {:else if shown === "acting"}
    <span class="dot teal"></span>
    <span class="text step">{run?.label || run?.status}</span>
    {#if inCard}
      <button onclick={() => send({ kind: "stop" })}>{tr("Stop")}</button>
    {/if}
  {:else if shown === "asking"}
    <span class="dot amber"></span>
    <span class="said">{question(run)}</span>
  {:else if shown === "stuck"}
    <span class="dot amber"></span>
    <span class="text">{run?.status}</span>
  {:else if shown === "replied"}
    <span class="dot teal"></span>
    <span class="said">{reply}</span>
  {:else if shown === "done"}
    <span class="ok"><Icon name="ok"/></span>
    <span class="said">{reply || run?.status}</span>
  {/if}
{/snippet}

<svelte:window onmousemove={move} onmouseup={release}/>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div bind:this={body} class={["island", shown, { docked, notched, open, joined, wide: joined && !notched }]}
     onmousedown={press}
     onmouseenter={() => hover(true)} onmouseleave={() => hover(false)}>
  <div class="top" bind:offsetWidth={topWidth}>
    {#if notched}
      <div class="band" style:height={`${notch[1]}px`}>
        {@render mascot()}
        <span style:width={`${notch[0]}px`}></span>
        <span class="side">{@render signal()}</span>
      </div>
    {:else}
      <div class="line">
        {@render mascot()}
        {@render signal()}
      </div>
    {/if}
  </div>
  {#if joined}
    <div class="below" style:width={notched ? `${topWidth}px` : null}>
      {#if open}
        <div class="line">
          <span class="faint">{listening ? tr("Listening") : tr("Not listening")}</span>
          <button class="chip" onclick={() => send({ kind: "listen", on: !listening })}>
            <Icon name={listening ? "mic" : "micoff"} size={13} color={listening ? "var(--teal)" : "#8e8e93"}/>
            {listening ? tr("Stop listening") : tr("Start listening")}
          </button>
          <button class="bare" aria-label={tr("Open window")} title={tr("Open window")}
                  onclick={() => { open = false; send({ kind: "unfold" }); }}>
            <Icon name="large" size={14}/>
          </button>
        </div>
      {/if}
      {#if said && shown !== "thinking"}
        <div class="line">{@render saying(open)}</div>
      {:else if open && reply}
        <p>{reply}</p>
      {/if}
      {#if hears}
        <div class="line heard">{@render words()}</div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .island {
    display: inline-flex;
    flex-direction: column;
    align-items: center;
    width: max-content;
    max-width: 440px;
    color: #f2f2f2;
    font-size: 13px;
    line-height: 1.4;
    cursor: default;
    user-select: none;
  }
  .top, .below {
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 8px;
    background: #0b0b0c;
  }
  .top {
    padding: 6px 10px;
    border-radius: 20px;
  }
  .docked .top {
    border-radius: 0 0 20px 20px;
  }
  .notched .top {
    padding: 0 10px;
    border-radius: 0 0 16px 16px;
  }
  .joined .top {
    border-bottom-left-radius: 0;
    border-bottom-right-radius: 0;
  }
  .wide .top, .wide .below {
    width: 300px;                          /* no notch: the island is this wide while it has words */
  }
  .wide .top .line {
    justify-content: center;
  }
  .below {
    max-height: 320px;                     /* a long reply scrolls in the card */
    overflow-y: auto;
    padding: 4px 12px 10px;
    border-radius: 0 0 18px 18px;
    font-size: 14px;                       /* the conversation, a little larger than the menu bar's 13 */
    font-weight: 500;
  }
  .band {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
  }
  .side {
    flex: none;
    width: 24px;                           /* the mascot's width */
    display: flex;
    justify-content: flex-end;
  }
  .line {
    display: flex;
    align-items: center;
    gap: 9px;
    min-width: 0;
    white-space: nowrap;
  }
  .heard {
    color: #cfcfcf;                        /* the user's words; Kalino's are whiter, with its teal dot */
  }
  .line:has(> .said) {
    align-items: flex-start;
  }
  .line:has(> .said) > .dot {
    margin-top: 6px;
  }
  .mascot {
    flex: none;
    display: grid;
  }
  .mascot.off {
    filter: grayscale(1);
    opacity: 0.55;
  }
  .mascot.on {
    animation: breathe 2.4s ease-in-out infinite;
  }
  .mascot.acting, .mascot.thinking {
    animation: hop 0.9s ease-in-out infinite;
  }
  @keyframes breathe {
    50% {
      opacity: 0.55;
      transform: scale(0.92);
    }
  }
  @keyframes hop {
    50% {
      transform: translateY(-2px);
    }
  }
  .waves {
    display: flex;
    align-items: center;
    gap: 2px;
    height: 16px;
  }
  .waves i {
    display: block;
    width: 3px;
    border-radius: 2px;
    background: var(--teal);
    transition: height 0.1s;
  }
  .side .dots {
    gap: 3px;
    padding: 0;
  }
  .side .waves {
    gap: 1.5px;
  }
  .side .waves i {
    width: 2.5px;
  }
  .words, .text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .words {
    direction: rtl;                        /* keep the latest words */
  }
  .step {
    max-width: 240px;
  }
  .said {
    min-width: 0;
    white-space: normal;
    display: -webkit-box;
    -webkit-line-clamp: 5;
    line-clamp: 5;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .said.hello {                          /* the greeting as Kalino comes up: the island at its largest */
    padding: 6px 4px 4px;
    font-size: 18px;
    font-weight: 600;
    letter-spacing: 0.01em;
  }
  .open .said {
    display: block;                        /* the whole reply while the pointer rests on it */
  }
  .dots {
    display: flex;
    gap: 4px;
    padding: 0 2px;
  }
  .dots i {
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: #dcdcdc;
    animation: blink 1.2s ease-in-out infinite;
  }
  .dots i:nth-child(2) {
    animation-delay: 0.2s;
  }
  .dots i:nth-child(3) {
    animation-delay: 0.4s;
  }
  @keyframes blink {
    50% {
      opacity: 0.25;
    }
  }
  .faint {
    margin-left: auto;
    color: #9a9a9a;
  }
  .dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
  }
  .teal {
    background: var(--teal);
  }
  .amber {
    background: var(--amber);
  }
  .ok {
    flex: none;
    display: grid;
    color: var(--teal);
  }
  button {
    flex: none;
    padding: 3px 10px;
    border: 0;
    border-radius: 12px;
    background: #2c2c2e;
    color: #fff;
    font: inherit;
    font-size: 12px;
    cursor: pointer;
  }
  button:hover {
    background: #3a3a3d;
  }
  .yes, .yes:hover {
    background: var(--teal);
  }
  .below .faint {
    margin: 0 auto 0 0;
  }
  .below .step {
    max-width: none;
  }
  .open .below .step {
    white-space: normal;
  }
  .below p {
    margin: 0;
    color: #f2f2f2;
    white-space: normal;
  }
  .chip {
    display: flex;
    align-items: center;
    gap: 5px;
    padding: 3px 9px 3px 7px;
  }
  .bare {
    display: grid;
    padding: 4px;
    border-radius: 8px;
    background: none;
    color: #bdbdbd;
  }
  @media (prefers-reduced-motion: reduce) {
    .mascot.on, .mascot.acting, .mascot.thinking, .dots i {
      animation: none;
    }
  }
</style>
