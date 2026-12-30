<!-- The window's head: at its far left the settings (⋯), a dot on them while a newer Kalino is out, or the way back to
     the conversation from them; then the title,
     and beside it, small, how the run stands (the state's words in its colour, the step's label after them; nothing while
     it rests), or that the core is not connected, in red, while the app says its core is not running. At the right: the
     microphone (a teal circle while the user is heard, crossed out while not: a click starts or stops listening, as the
     app's shortcut does), the pin (pinned, the window stays while the user speaks),
     the switch between the small panel at the side of the screen and the large window, the button that minimizes the
     small window (the large one has the system's) and the one that hides it (the menu bar or the tray shows it again). A press on the head anywhere but its buttons moves the window
     with the pointer (drag), as a title bar does. -->
<script lang="ts">
  import type * as P from "./gen/protocol";
  import { send, tr } from "./host";
  import { DOWN, STATES, idle } from "./look";
  import Knob from "./Knob.svelte";

  let { state, core, settings, newer, large, listening, pinned, onsettings, onlisten, onpin, onlayout, onhide }: {
    state: P.State | null;
    core: P.HostMessage["host"]["core"] | null;
    settings: boolean;
    newer: boolean;
    large: boolean;
    listening: boolean;
    pinned: boolean;
    onsettings: () => void;
    onlisten: () => void;
    onpin: () => void;
    onlayout: () => void;
    onhide: () => void;
  } = $props();

  const away = $derived(settings ? tr("Back") : tr("Settings"));
  const other = $derived(large ? tr("Small window") : tr("Large window"));
  const hear = $derived(listening ? tr("Stop listening") : tr("Start listening"));

  /** A press on the head but on its buttons: the app moves the window with the pointer. */
  function drag(e: MouseEvent) {
    if (e.button === 0 && !(e.target as HTMLElement).closest("button")) {
      send({ kind: "drag" });
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<header onmousedown={drag}>
  <Knob label={away} icon={settings ? "back" : "settings"} marked={newer && !settings} tip="start" onclick={onsettings}/>
  <div class="middle">
    <span class="title">{settings ? tr("Settings") : "Kalino"}</span>
    {#if core && !core.running}
      <span class="state" style:--state={DOWN}>
        <span class="dot"></span>
        <span class="status">{tr("Not connected")}</span>
      </span>
    {:else if state && !idle(state) && !settings}
      <span class="state" style:--state={STATES[state.state]}>
        <span class="dot"></span>
        <span class="status">{state.status}</span>
        {#if state.label}
          <span class="label">{state.label}</span>
        {/if}
      </span>
    {/if}
  </div>
  <Knob label={hear} icon={listening ? "mic" : "micoff"} lit={listening} onclick={onlisten}/>
  <Knob label={pinned ? tr("Unpin window") : tr("Pin window")} icon="pin" lit={pinned} onclick={onpin}/>
  <Knob label={other} icon={large ? "docked" : "large"} onclick={onlayout}/>
  {#if !large}
    <Knob label={tr("Minimize")} icon="minimize" onclick={() => send({ kind: "minimize" })}/>
  {/if}
  <Knob label={tr("Hide window")} icon="hide" tip="end" onclick={onhide}/>
</header>

<style>
  header {
    flex: none;
    display: flex;
    align-items: center;
    gap: 4px;
    min-height: 46px;
    padding: 8px 10px 8px 8px;
    box-sizing: border-box;
    border-bottom: 1px solid var(--rule);
  }
  .middle {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: baseline;
    gap: 8px;
    padding-left: 4px;
  }
  .title {
    flex: none;
    font-size: 15px;
    font-weight: 600;
    color: var(--ink);
  }
  .state {
    min-width: 0;
    display: flex;
    align-items: baseline;
    gap: 5px;
    font-size: 12px;
    white-space: nowrap;
  }
  .dot {
    flex: none;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--state);
    align-self: center;
  }
  .status {
    flex: none;
    color: var(--state);
    font-weight: 600;
  }
  .label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--faint);
  }
</style>
