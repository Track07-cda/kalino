<!-- A line of the conversation. The user's words in a pale teal bubble on the right by the user's avatar; the
     assistant's in a pale grey one on the left by its own, the model's words under them in small grey print, after its
     tone's icon when it has one (a step that did not work); dark words in both, each bubble's tail pointing at its
     avatar. A note reads as a chat's system line: small grey words in the middle, after its tone's icon when it has a
     tone. -->
<script lang="ts">
  import type { Row } from "./conversation";
  import { TONES } from "./look";
  import Avatar from "./Avatar.svelte";
  import Icon from "./Icon.svelte";

  let { row }: { row: Row } = $props();
  const tone = $derived(TONES[row.tone]);
</script>

{#if row.who !== "note"}
  <div class={["bubbled", { user: row.who === "user" }]}>
    <Avatar user={row.who === "user"}/>
    <div class="bubble">
      <div class="said">
        {#if row.tone}
          <span class="icon"><Icon name={tone.icon} size={13} color={tone.color}/></span>
        {/if}
        <div class="words">{row.text}</div>
      </div>
      {#if row.detail}
        <div class="detail">{row.detail}</div>
      {/if}
    </div>
  </div>
{:else}
  <div class="note">
    {#if row.tone}
      <span class="icon"><Icon name={tone.icon} size={13} color={tone.color}/></span>
    {/if}
    <span class="words">{row.text}</span>
  </div>
{/if}

<style>
  .bubbled {
    --bubble-fill: var(--bubble);
    display: flex;
    align-items: flex-start;
    gap: 4px;
    padding-right: calc(var(--avatar) + 8px - var(--tail));
  }
  .bubbled.user {
    --bubble-fill: var(--bubble-user);
    flex-direction: row-reverse;
    padding-right: 0;
    padding-left: calc(var(--avatar) + 8px - var(--tail));
  }
  .bubble {
    position: relative;
    min-width: 0;
    min-height: calc(var(--avatar) + 4px);
    box-sizing: border-box;
    margin-left: var(--tail);
    padding: 9px 12px;
    border-radius: 6px;
    background: var(--bubble-fill);
    color: var(--ink);
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 3px;
  }
  .bubble::before {
    content: "";
    position: absolute;
    top: calc(var(--avatar) / 2 - 5px);
    left: calc(-1 * var(--tail));
    border: 5px solid transparent;
    border-left: 0;
    border-right: var(--tail) solid var(--bubble-fill);
  }
  .user .bubble {
    margin-left: 0;
    margin-right: var(--tail);
  }
  .user .bubble::before {
    left: auto;
    right: calc(-1 * var(--tail));
    border-right: 0;
    border-left: var(--tail) solid var(--bubble-fill);
  }
  .said {
    display: flex;
    align-items: flex-start;
    gap: 6px;
  }
  .bubble .words {
    min-width: 0;
    font-size: 14px;
    line-height: 1.45;
  }
  .detail {
    font-size: 11px;
    line-height: 1.4;
    color: var(--faint);
  }
  .bubble .words, .detail {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
    -webkit-user-select: text;
  }
  .note {
    display: flex;
    justify-content: center;
    align-items: flex-start;
    gap: 6px;
    padding: 0 18px;
  }
  .icon {
    flex: none;
    padding-top: 2px;                   /* level with the first line's middle */
  }
  .said .icon {
    padding-top: 3px;
  }
  .note .words {
    font-size: 12px;
    line-height: 1.4;
    color: var(--faint);
    text-align: center;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>
