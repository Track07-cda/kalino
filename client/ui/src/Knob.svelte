<!-- An icon button with its tooltip; lit (teal circle) or marked (dot). -->
<script lang="ts">
  import type { IconName } from "./look";
  import Icon from "./Icon.svelte";

  let { label, icon, lit = false, marked = false, tip = "middle", onclick }:
    { label: string; icon: IconName; lit?: boolean; marked?: boolean; tip?: "start" | "middle" | "end";
      onclick: () => void } = $props();
</script>

<button class={{ lit }} aria-label={label} {onclick}>
  <Icon name={icon}/>
  {#if marked}
    <span class="mark"></span>
  {/if}
  <span class={["tip", tip]} aria-hidden="true">{label}</span>
</button>

<style>
  button {
    position: relative;
    flex: none;
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    padding: 0;
    border: 0;
    border-radius: 6px;
    background: none;
    color: var(--icon);
    cursor: pointer;
  }
  button:hover {
    background: var(--hover);
    color: var(--ink);
  }
  .tip {
    position: absolute;
    top: calc(100% + 5px);
    z-index: 10;
    padding: 3px 7px;
    border-radius: 5px;
    background: var(--ink);
    color: var(--white);
    font-size: 12px;
    line-height: 1.4;
    white-space: nowrap;
    pointer-events: none;
    opacity: 0;
    transition: opacity 0.12s;
  }
  .middle {
    left: 50%;
    transform: translateX(-50%);
  }
  .start {
    left: 0;
  }
  .end {
    right: 0;
  }
  button:hover .tip {
    opacity: 1;
    transition-delay: 0.45s;
  }
  @media (prefers-reduced-motion: reduce) {
    .tip, button:hover .tip {
      transition: none;
    }
  }
  .mark {
    position: absolute;
    top: 4px;
    right: 4px;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--teal);
    box-shadow: 0 0 0 1.5px var(--white);
  }
  .lit, .lit:hover {
    border-radius: 50%;
    background: var(--teal);
    color: var(--white);
  }
</style>
