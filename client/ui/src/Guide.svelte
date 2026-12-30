<!-- The first start, step by step (guide.ts): how the user is heard (each way as the settings show it: on this
     computer, picked with a click, or an API with its fields), connect a model (a way, then a provider, its fields or its sign-in, then
     use it), the permissions the app still lacks (each with what it is for, and the page of System Settings that gives
     it), the voice models coming down (how far, or why they did not come and trying again), and then the conversation.
     A step moves on by itself once the core or the app says what it needs is there; Later, on every step, goes straight
     to the conversation. -->
<script lang="ts">
  import type * as P from "./gen/protocol";
  import { send, tr } from "./host";
  import { TONES } from "./look";
  import { laterUse, PERMISSIONS, progress, step, type Transfer } from "./guide";
  import { card } from "./settings";
  import Button from "./Button.svelte";
  import Icon from "./Icon.svelte";
  import Provider from "./Provider.svelte";

  let { status, missing, downloads, onclose }: {
    status: P.Status | null;
    missing: P.Permission[] | null;
    downloads: Transfer[];
    onclose: () => void;
  } = $props();

  const now = $derived(step({ status, missing, downloads }));
  const ways = $derived(status?.groups.filter((g) => g.providers.length) ?? []);
  let way: string | null = $state(null);         // the title of the way picked
  let open = $state("");                          // the provider whose fields are shown
  let asked: Transfer[] | null = $state.raw(null);   // the downloads as they stood when Try again was pressed
  const picked = $derived(ways.find((g) => g.title === way));
  const asks = $derived((missing ?? []).map((m) => ({ id: m, ...PERMISSIONS[m]() })));
  const bars = $derived(downloads.map((d) => ({ ...d, ...progress(d) })));
  const failed = $derived(downloads.some((d) => d.state === "failed"));

  /** A way to connect a model: its providers, the one there is opened. */
  function choose(g: (typeof ways)[number]) {
    way = g.title;
    open = g.providers.length === 1 ? g.providers[0].id : "";
  }

  function retry() {
    send({ kind: "retry" });
    asked = downloads;
    const now = downloads;
    setTimeout(() => {                       // no word of a download since: it may be tried again
      if (asked === now) {
        asked = null;
      }
    }, 10000);
  }

  /** Later: the guide closes; a start still waiting for a way of hearing takes this computer's, the default. */
  function later() {
    const use = laterUse(status);
    if (use) {
      send(use);
    }
    onclose();
  }
</script>

<div class="guide">
  {#if now === "speech"}
    <h2>{tr("Speech recognition")}</h2>
    <div class="list">
      {#each status?.speech?.providers ?? [] as p (p.id)}
        <Provider provider={p} inUse={p.id === status?.speech?.use} open={open === p.id}
                  ontoggle={() => (open = open === p.id ? "" : p.id)}/>
      {/each}
    </div>
    {#if status?.note}
      <p class="said"><Icon name={TONES[status.tone].icon} color={TONES[status.tone].color} size={14}/><span>{status.note}</span></p>
    {/if}
  {:else if now === "model"}
    <h2>{tr("Connect a model")}</h2>
    {#if !status}
      <p class="said"><Icon name="wait" color={TONES.wait.color} size={14}/><span>{card(null)[0].text}</span></p>
    {:else if !picked}
      <div class="list">
        {#each ways as g, i (i)}
          <button class="item" onclick={() => choose(g)}>
            <span class="names">
              <span class="title">{g.title}</span>
              <span class="detail">{g.providers.map((p) => p.title || p.id).join(tr(", "))}</span>
            </span>
            <Icon name="chevron" size={12}/>
          </button>
        {/each}
      </div>
    {:else}
      <button class="other" onclick={() => (way = null)}><Icon name="back" size={12}/>{tr("Other options")}</button>
      <div class="list">
        {#each picked.providers as p (p.id)}
          <Provider provider={p} inUse={p.id === status.use} open={open === p.id}
                    ontoggle={() => (open = open === p.id ? "" : p.id)}/>
        {/each}
      </div>
    {/if}
    {#each card(status).slice(1) as s, i (i)}
      <p class="said"><Icon name={TONES[s.tone].icon} color={TONES[s.tone].color} size={14}/><span>{s.text}</span></p>
    {/each}
  {:else if now === "permissions"}
    <h2>{tr("Grant permissions")}</h2>
    <div class="list">
      {#each asks as p (p.id)}
        <div class="item">
          <span class="names"><span class="title">{p.name}</span></span>
          <span class="actions">
            <Button onclick={() => send({ kind: "permissions", open: p.id })}>{tr("Open")}</Button>
          </span>
        </div>
      {/each}
    </div>
  {:else if now === "voice"}
    <h2>{tr("Downloading voice models")}</h2>
    <div class="list">
      {#each bars as d (d.id)}
        <div class="download">
          <div class="top"><span class="title">{d.title}</span><span class="detail">{d.text}</span></div>
          <div class="bar" role="progressbar" aria-label={d.title} aria-valuemin={0} aria-valuemax={100}
               aria-valuenow={Math.round(d.part * 100)}>
            <span class={[d.state]} style:width={`${d.part * 100}%`}></span>
          </div>
          {#if d.state === "failed" && d.error}
            <p class="said"><Icon name="error" color={TONES.error.color} size={14}/><span>{d.error}</span></p>
          {/if}
        </div>
      {/each}
    </div>
    {#if failed}
      <div class="actions">
        <Button primary disabled={asked === downloads} onclick={retry}>{tr("Try again")}</Button>
      </div>
    {/if}
  {:else}
    <h2>{tr("Done")}</h2>
    <div class="actions"><Button primary onclick={onclose}>{tr("Start")}</Button></div>
  {/if}
  {#if now !== "done"}
    <button class="later" onclick={later} disabled={!status}>{tr("Later")}</button>
  {/if}
</div>

<style>
  .guide {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 10px;
    box-sizing: border-box;
    width: 100%;
    max-width: min(var(--column), 560px);
    margin: 0 auto;
    padding: 18px 14px 16px;
  }
  h2 {
    margin: 0;
    font-size: 16px;
    font-weight: 600;
    color: var(--ink);
  }
  p {
    margin: 0;
    font-size: 12.5px;
    line-height: 1.45;
    color: var(--icon);
  }
  .detail {
    font-size: 11.5px;
    color: var(--faint);
  }
  .said {
    display: flex;
    align-items: flex-start;
    gap: 7px;
  }
  .list {
    overflow: hidden;
    border-radius: 10px;
    background: var(--card);
  }
  .item {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    box-sizing: border-box;
    padding: 9px 10px;
    border: 0;
    background: none;
    text-align: left;
  }
  button.item {
    cursor: pointer;
  }
  button.item:hover {
    background: var(--fill);
  }
  .item + .item, .download + .download {
    border-top: 1px solid var(--rule);
  }
  .names {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .title {
    font-size: 13px;
  }
  .other, .later {
    align-self: flex-start;
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 2px 0;
    border: 0;
    background: none;
    color: var(--teal);
    font-size: 12.5px;
    cursor: pointer;
  }
  .later {
    margin-top: 4px;
    color: var(--faint);
  }
  .download {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px;
  }
  .top {
    display: flex;
    justify-content: space-between;
    gap: 8px;
  }
  .bar {
    height: 6px;
    border-radius: 3px;
    background: var(--edge);
    overflow: hidden;
  }
  .bar span {
    display: block;
    height: 100%;
    border-radius: 3px;
    background: var(--teal);
    transition: width 0.3s;
  }
  .bar span.failed {
    background: var(--red);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
</style>
