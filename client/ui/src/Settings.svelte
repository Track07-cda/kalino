<!-- The settings: how things stand, the general ones, the model, the voice, storage, updating and quitting; beside them
     the ways to connect a model and to recognize speech. -->
<script lang="ts">
  import type * as P from "./gen/protocol";
  import { send, tr } from "./host";
  import { TONES } from "./look";
  import { atDefault, card, changeKeys, choose, configure, folderName, label, listed, LISTED, pick, shelves, shown,
           update }
    from "./settings";
  import Icon from "./Icon.svelte";
  import Popup from "./Popup.svelte";
  import Provider from "./Provider.svelte";

  let { status, core, config, keys, unfinished, onguide }: {
    status: P.Status | null;
    core: P.HostMessage["host"]["core"] | null;
    config: P.Item[];
    keys: string;
    unfinished: boolean;
    onguide: () => void;
  } = $props();
  let open = $state("");                       // the provider whose fields are shown
  let askedAt = $state<string | null>(null);   // the shortcut when the app was asked for a new one, till a key comes
  const asking = $derived(askedAt === keys);

  function changeShortcut(): void {
    askedAt = keys;
    send(changeKeys());
  }

  const said = $derived(card(status));
  const speech = $derived(status?.speech);

  /** The settings the core sends for one part of the page: the general ones, with the model in use, the voice, the
   *  records. */
  const grouped = (group: P.Item["group"]) => config.filter((i) => i.group === group && listed(i, keys));
  const picked = (models: P.Status["models"]) => models.find((m) => m.on);      // a provider's model in use, if one is

  const updating = $derived(update(status));
</script>

{#snippet setting(item: P.Item)}
  <div class="setting">
    {#if item.kind === "switch"}
      <button class="item" role="switch" aria-checked={item.value === true}
              onclick={() => send(configure(item, item.value !== true))}>
        <span class="grow">{item.title}</span>
        <span class={["switch", { on: item.value === true }]}></span>
      </button>
    {:else if item.kind === "choice"}
      <div class="item">
        <span class="grow">{item.title}</span>
        <Popup label={item.title} value={String(item.value)} choices={item.choices ?? []}
               names={(item.choices ?? []).map((c) => label(item, c))} onchange={(v) => send(configure(item, v))}/>
      </div>
    {:else}
      <div class="item">
        <span class="grow">{item.title}</span>
        {#if item.kind === "folder"}
          <span class="value" title={shown(item, keys)}>
            <Icon name="folder" size={14} color="var(--teal)"/>{folderName(shown(item, keys))}
          </span>
          {#if !atDefault(item)}
            <button class="push" onclick={() => send(configure(item, null))}>{tr("Default")}</button>
          {/if}
          <button class="push" onclick={() => send(choose(item))}>{tr("Change")}</button>
        {:else if item.kind === "keys"}
          <span class="value">{asking ? tr("Press a new shortcut") : shown(item, keys)}</span>
          {#if !atDefault(item)}
            <button class="push" onclick={() => send(configure(item, null))}>{tr("Default")}</button>
          {/if}
          <button class="push" onclick={changeShortcut}>{tr("Change")}</button>
        {:else}
          <span class="value">{shown(item, keys)}</span>
        {/if}
      </div>
    {/if}
    {#if item.note}
      <div class="note">{item.note}</div>
    {/if}
  </div>
{/snippet}

<svelte:window onkeyup={() => (askedAt = null)} onblur={() => (askedAt = null)}/>

<div class="settings">
  <div class="side">
    <section class="card">
      {#each said as s, i (i)}
        <div class={["said", { first: i === 0 }]}>
          <Icon name={TONES[s.tone].icon} color={TONES[s.tone].color} size={i === 0 ? 16 : 14}/>
          <span>{s.text}</span>
        </div>
      {/each}
    </section>
    {#if unfinished}
      <section class="list">
        <button class="item" onclick={onguide}>
          <Icon name="wait" color={TONES.wait.color} size={14}/>
          <span class="grow">{tr("Finish setup")}</span>
          <Icon name="chevron" size={12}/>
        </button>
      </section>
    {/if}
    {#if grouped("general").length}
      <section>
        <h2>{tr("General")}</h2>
        <div class="list general">
          {#each grouped("general") as item (item.name)}
            {@render setting(item)}
          {/each}
        </div>
      </section>
    {/if}
    {#if status}
      <section>
        <h2>{tr("Model")}</h2>
        <div class="list">
          {#each shelves(status) as shelf, i (i)}
            <div class="shelf">{shelf.title}</div>
            {#if shelf.models.length > LISTED}
              <div class={["item", "model", { on: !!picked(shelf.models) }]}>
                <Icon name={picked(shelf.models) ? "ok" : "circle"} size={14}/>
                <span class="grow"></span>
                <Popup label={shelf.title} value={picked(shelf.models)?.model ?? ""} choices={shelf.models.map((m) => m.model)}
                       placeholder={tr("Choose")}
                       onchange={(v) => { const m = shelf.models.find((x) => x.model === v); if (m) send(pick(m)); }}/>
              </div>
            {:else}
              {#each shelf.models as m, j (j)}
                <button class={["item", "model", { on: m.on }]} aria-pressed={m.on} onclick={() => send(pick(m))}>
                  <Icon name={m.on ? "ok" : "circle"} size={14}/>
                  <span>{m.model}</span>
                </button>
              {/each}
            {/if}
          {:else}
            <div class="empty">{tr("No models available")}</div>
          {/each}
        </div>
        {#if grouped("model").length}
          <div class="list general tuning">
            {#each grouped("model") as item (item.name)}
              {@render setting(item)}
            {/each}
          </div>
        {/if}
      </section>
    {/if}
    {#if grouped("voice").length}
      <section>
        <h2>{tr("Voice")}</h2>
        <div class="list general">
          {#each grouped("voice") as item (item.name)}
            {@render setting(item)}
          {/each}
        </div>
      </section>
    {/if}
    {#if grouped("records").length}
      <section>
        <h2>{tr("Storage")}</h2>
        <div class="list general">
          {#each grouped("records") as item (item.name)}
            {@render setting(item)}
          {/each}
        </div>
      </section>
    {/if}
    {#if core && !core.running}
      <section>
        <h2>{tr("Details")}</h2>
        <div class="list">
          {#if core.lines.length}
            <pre class="lines">{core.lines.join("\n")}</pre>
          {:else}
            <div class="item quiet">{tr("Not connected")}</div>
          {/if}
        </div>
      </section>
    {/if}
    <section class="list general">
      {#if updating}
        <div class="setting">
          <button class="item update" disabled={!updating.event} onclick={() => updating.event && send(updating.event)}>
            <Icon name={updating.busy ? "wait" : "update"} size={14}
                  color={updating.busy ? TONES.wait.color : updating.newer ? TONES.tip.color : TONES[""].color}/>
            <span class="grow">{updating.text}</span>
            {#if updating.newer}
              <span class="fresh" aria-hidden="true"></span>
            {/if}
            <span class="value">{updating.version}</span>
          </button>
          {#if updating.error}
            <div class="note">{updating.error}</div>
          {/if}
        </div>
      {/if}
      <div class="setting">
        <button class="item" onclick={() => send({ kind: "quit" })}>
          <Icon name="quit" size={14}/>
          <span>{tr("Quit Kalino")}</span>
        </button>
      </div>
    </section>
  </div>
  {#if status}
    <section class="main">
      <h2>{tr("Connect a model")}</h2>
      {#each status.groups.filter((g) => g.providers.length) as g, i (i)}
        <div class="shelf">{g.title}</div>
        <div class="list">
          {#each g.providers as p (p.id)}
            <Provider provider={p} inUse={p.id === status.use} open={open === p.id}
                      ontoggle={() => (open = open === p.id ? "" : p.id)}/>
          {/each}
        </div>
      {/each}
      {#if speech}
        <h2 class="later">{tr("Speech recognition")}</h2>
        <div class="list">
          {#each speech.providers as p (p.id)}
            <Provider provider={p} inUse={p.id === speech.use} open={open === p.id}
                      ontoggle={() => (open = open === p.id ? "" : p.id)}/>
          {/each}
        </div>
      {/if}
    </section>
  {/if}
</div>

<style>
  .settings {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    align-content: start;
    gap: 14px;
    padding: 14px 12px 18px;
  }
  @media (min-width: 720px) {
    :global(.large) .settings {
      grid-template-columns: minmax(240px, 320px) minmax(0, 560px);
      justify-content: center;
      column-gap: 20px;
    }
  }
  .side {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  section {
    margin: 0;
  }
  h2 {
    margin: 0 0 7px 4px;
    font-size: 13px;
    font-weight: 600;
    color: var(--ink);
  }
  h2.later {
    margin-top: 18px;
  }
  .card {
    display: flex;
    flex-direction: column;
    gap: 7px;
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--card);
  }
  .said {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    font-size: 11.5px;
    line-height: 1.4;
    color: var(--icon);
  }
  .said.first {
    font-size: 13px;
    font-weight: 600;
    color: var(--ink);
  }
  .list {
    overflow: hidden;
    border-radius: 10px;
    background: var(--card);
  }
  .shelf {
    margin: 12px 0 6px 4px;
    font-size: 12px;
    font-weight: 500;
    color: var(--icon);
  }
  .list .shelf {
    margin: 0;
    padding: 8px 12px 2px;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    min-height: 38px;
    box-sizing: border-box;
    padding: 7px 12px;
    border: 0;
    background: none;
    text-align: left;
    font-size: 13px;
    cursor: pointer;
  }
  .item:hover:not(:disabled) {
    background: var(--fill);
  }
  .item:disabled {
    cursor: default;
    color: var(--icon);
  }
  .model {
    color: var(--ink);
  }
  .model :global(svg) {
    color: var(--pale);
  }
  .model.on :global(svg) {
    color: var(--teal);
  }
  .grow {
    flex: 1;
  }
  .quiet {
    color: var(--icon);
    cursor: default;
  }
  .tuning {
    margin-top: 8px;
  }
  .general .setting + .setting::before {       /* a line between rows, from where the words start */
    content: "";
    display: block;
    height: 1px;
    margin-left: 12px;
    background: var(--rule);
  }
  .general div.item {
    cursor: default;
  }
  .general div.item:hover {
    background: none;
  }
  .value {
    min-width: 0;
    max-width: 60%;
    display: flex;
    align-items: center;
    gap: 5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
    color: var(--ink);
  }
  .fresh {                               /* a newer Kalino is out, as the dot on the settings button says */
    flex: none;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--teal);
  }
  .note {
    padding: 0 12px 9px;
    font-size: 12px;
    line-height: 1.4;
    color: var(--red);
  }
  .push {                                /* a push button as the Mac draws one: white, a hairline and a soft shadow */
    flex: none;
    padding: 3px 10px;
    border: 0;
    border-radius: 6px;
    background: var(--white);
    box-shadow: 0 0 0 0.5px rgb(0 0 0 / 0.18), 0 1px 1.5px rgb(0 0 0 / 0.08);
    font-size: 12.5px;
    color: var(--ink);
    cursor: pointer;
  }
  .push:active {
    background: var(--fill);
  }
  .switch {                               /* the Mac's switch: a well, and a knob that casts a shadow */
    flex: none;
    position: relative;
    width: 32px;
    height: 19px;
    border-radius: 10px;
    background: #e2e2e4;
    box-shadow: inset 0 0 0 0.5px rgb(0 0 0 / 0.08);
    transition: background 0.18s;
  }
  .switch::after {
    content: "";
    position: absolute;
    top: 1.5px;
    left: 1.5px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: var(--white);
    box-shadow: 0 1px 2px rgb(0 0 0 / 0.22), 0 0 0 0.5px rgb(0 0 0 / 0.06);
    transition: transform 0.18s;
  }
  .switch.on {
    background: var(--teal);
    box-shadow: none;
  }
  .switch.on::after {
    transform: translateX(13px);
  }
  .lines {
    margin: 0;
    padding: 9px 10px;
    font-family: var(--mono);
    font-size: 11px;
    line-height: 1.5;
    color: var(--icon);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
    -webkit-user-select: text;
    cursor: text;
  }
  .empty {
    padding: 11px 12px;
    font-size: 13px;
    color: var(--faint);
  }
</style>
