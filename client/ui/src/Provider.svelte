<!-- One provider in the settings: a check on the one in use, nothing on the others; its name, and under it what it still
     needs where the core says so. A click on a provider that is ready uses it at once; on one that still needs something,
     or on the one in use, it opens its fields, as its arrow does for any.
     Opened, its fields, the first one it still needs taking the typing. A secret shows only whether it is set; what is
     typed in it goes to the core once and is gone from the box; what is typed in another stays there. Its first button
     signs in where the provider needs that, else uses it with what was typed (once nothing it needs is missing); Save
     keeps what was typed without changing the model in use. One reached by signing in has Sign out once it is signed
     in. -->
<script lang="ts">
  import type * as P from "./gen/protocol";
  import { send, tr } from "./host";
  import { needsLogin, save, useIt, type Typed } from "./settings";
  import Button from "./Button.svelte";
  import Icon from "./Icon.svelte";
  import Popup from "./Popup.svelte";

  let { provider, inUse, open, ontoggle }: {
    provider: P.Provider;
    inUse: boolean;
    open: boolean;
    ontoggle: () => void;
  } = $props();

  let typed: Typed = $state({});
  let form: HTMLFormElement | undefined = $state();

  $effect(() => {                            // opened: the first field still needed takes the typing
    if (open && form) {
      (form.querySelector(".missing input") as HTMLInputElement | null)?.focus();
    }
  });
  const login = $derived(needsLogin(provider));
  const signedIn = $derived(!!provider.login && !login);    // one reached by signing in, signed in now
  const using = $derived(useIt(provider, typed));
  const saving = $derived(save(provider, typed));

  function go(e: P.Event | null) {
    if (!e) {
      return;
    }
    send(e);
    if (e.kind !== "login") {                // a secret goes from the box at once; the rest stay, should the core say no
      typed = Object.fromEntries(Object.entries(typed).filter(([k]) => !provider.fields.some((f) => f.name === k && f.secret)));
    }
  }

  /** A click on the row: a provider ready and not in use is used as it is, at once; any other opens or closes its
   *  fields (what it still needs, or what to change). */
  function pick() {
    const now = provider.ready && !inUse ? useIt(provider, {}) : null;
    if (now) {
      go(now);
    } else {
      ontoggle();
    }
  }

  /** Enter in a field, or the form's one submit button: use the provider while it is not in use (and needs no
   *  sign-in), else keep what was typed. */
  function submit(e: SubmitEvent) {
    e.preventDefault();
    go(!login && !inUse ? using : saving);
  }
</script>

<div class="provider">
  <div class="line">
    <button class="head" onclick={pick}>
      <span class="mark">
        {#if inUse}
          <Icon name="check" color="var(--teal)"/>
        {/if}
      </span>
      <span class="names">
        <span class="title">{provider.title || provider.id}</span>
        {#if provider.detail}
          <span class="detail">{provider.detail}</span>
        {/if}
      </span>
    </button>
    <button class={["more", { open }]} aria-label={tr("Details")} aria-expanded={open} onclick={ontoggle}>
      <Icon name="chevron" size={12}/>
    </button>
  </div>
  {#if open}
    <form bind:this={form} onsubmit={submit}>
      {#each provider.fields as f (f.name)}
        {#if f.choices?.length}
          <div class={["field", "row", { missing: f.missing }]}>
            <span class="name">{f.title}</span>
            <Popup label={f.title} value={typed[f.name] ?? f.value ?? ""} choices={f.choices}
                   placeholder={f.value ? "" : tr("Choose")} onchange={(v) => (typed[f.name] = v)}/>
          </div>
        {:else}
        <label class={["field", { missing: f.missing }]}>
          <span class="name">
            {f.title}
            {#if f.secret}
              <span class={["set", { yes: f.set }]}>{f.set ? tr("set") : tr("not set")}</span>
            {/if}
          </span>
          {#if f.secret}
            <input type="password" autocomplete="off" value={typed[f.name] ?? ""}
                   placeholder={f.set ? "••••••••" : ""}
                   oninput={(e) => (typed[f.name] = e.currentTarget.value)}>
          {:else}
            <input type="text" autocomplete="off" spellcheck="false" value={typed[f.name] ?? f.value ?? ""}
                   oninput={(e) => (typed[f.name] = e.currentTarget.value)}>
          {/if}
        </label>
        {/if}
      {/each}
      <div class="actions">
        {#if login}
          <Button primary onclick={() => go(using)}>{provider.login || tr("Use")}</Button>
          <Button type="submit" disabled={!saving}>{tr("Save")}</Button>
        {:else if inUse}
          <Button primary type="submit" disabled={!saving}>{tr("Save")}</Button>
        {:else}
          <Button primary type="submit" disabled={!using}>{tr("Use")}</Button>
          <Button disabled={!saving} onclick={() => go(saving)}>{tr("Save")}</Button>
        {/if}
        {#if provider.checks && provider.ready}
          <Button onclick={() => send({ kind: "check", provider: provider.id })}>{tr("Check")}</Button>
        {/if}
        {#if signedIn}
          <Button onclick={() => send({ kind: "logout", provider: provider.id })}>{tr("Sign out")}</Button>
        {/if}
      </div>
    </form>
  {/if}
</div>

<style>
  .provider:not(:first-child)::before {        /* a line between rows, from where the words start */
    content: "";
    display: block;
    height: 1px;
    margin-left: 36px;
    background: var(--rule);
  }
  .line {                                      /* the row: the provider, and its arrow */
    display: flex;
    align-items: stretch;
  }
  .head {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 38px;
    padding: 8px 4px 8px 12px;
    border: 0;
    background: none;
    text-align: left;
    cursor: pointer;
  }
  .head:hover, .more:hover {
    background: var(--fill);
  }
  .names {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .title {
    font-size: 13px;
  }
  .detail {
    font-size: 12px;
    color: var(--faint);
  }
  .mark {
    flex: none;
    width: 16px;
  }
  .more {                                      /* the arrow at the right that opens the fields */
    flex: none;
    display: flex;
    align-items: center;
    padding: 0 12px 0 8px;
    border: 0;
    background: none;
    color: var(--faint);
    cursor: pointer;
  }
  .more :global(svg) {
    transition: transform 0.15s;
  }
  .more.open :global(svg) {
    transform: rotate(90deg);
  }
  form {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 2px 12px 12px 36px;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .name {
    font-size: 12px;
    color: var(--icon);
  }
  .row {                                       /* a choice: its name, and the pop-up at the right */
    flex-direction: row;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    min-height: 26px;
  }
  .missing .name {
    color: var(--red);
  }
  .set {
    margin-left: 4px;
    padding: 0 5px;
    border-radius: 4px;
    background: var(--edge);
    color: var(--faint);
    font-size: 10.5px;
  }
  .set.yes {
    background: var(--teal-pale);
    color: var(--teal);
  }
  input {
    box-sizing: border-box;
    width: 100%;
    padding: 5px 8px;
    border: 1px solid var(--edge);
    border-radius: 6px;
    background: var(--white);
    font-size: 13px;
    outline: none;
  }
  input:focus {
    border-color: var(--teal);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
</style>
