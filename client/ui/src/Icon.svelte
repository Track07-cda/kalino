<!-- An icon in a 16 by 16 box, drawn in the colour it is given, else in the colour of the words around it: a filled
     circle or triangle with its mark in white on it, as the Mac draws its symbols. -->
<script lang="ts">
  import type { IconName } from "./look";

  let { name, size = 16, color }: { name: IconName; size?: number; color?: string } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 16 16" aria-hidden="true" style:color={color}>
  {#if name === "tip"}
    <path fill="currentColor" d="M8 1.2a4.6 4.6 0 0 0-2.7 8.3c.5.4.8.9.8 1.4v.6h3.8v-.6c0-.5.3-1 .8-1.4A4.6 4.6 0 0 0 8 1.2z"/>
    <path fill="currentColor" d="M6.1 12.7h3.8v.7c0 .6-.5 1.1-1.1 1.1H7.2c-.6 0-1.1-.5-1.1-1.1z"/>
  {:else if name === "ok"}
    <circle cx="8" cy="8" r="7" fill="currentColor"/>
    <path class="mark" d="m4.7 8.2 2.2 2.2 4.3-4.6" fill="none" stroke-width="1.7" stroke-linecap="round"
          stroke-linejoin="round"/>
  {:else if name === "wait"}
    <path d="M3.8 1.8h8.4M3.8 14.2h8.4M5 1.8c0 3.2 3 3.6 3 6.2s-3 3-3 6.2M11 1.8c0 3.2-3 3.6-3 6.2s3 3 3 6.2" fill="none"
          stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>
  {:else if name === "error"}
    <path fill="currentColor" d="M7 1.9a1.2 1.2 0 0 1 2 0l6.3 11a1.2 1.2 0 0 1-1 1.8H1.7a1.2 1.2 0 0 1-1-1.8z"/>
    <path class="mark" d="M8 5.6v4" stroke-width="1.7" stroke-linecap="round"/>
    <circle class="spot" cx="8" cy="12.1" r="1"/>
  {:else if name === "plain"}
    <circle cx="8" cy="8" r="6.4" fill="none" stroke="currentColor" stroke-width="1.3"/>
    <path d="M8 7.2v4" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>
    <circle cx="8" cy="4.9" r=".95" fill="currentColor"/>
  {:else if name === "settings"}
    <circle cx="3" cy="8" r="1.5" fill="currentColor"/>
    <circle cx="8" cy="8" r="1.5" fill="currentColor"/>
    <circle cx="13" cy="8" r="1.5" fill="currentColor"/>
  {:else if name === "mic"}
    <rect x="5.4" y="1.3" width="5.2" height="8.6" rx="2.6" fill="currentColor"/>
    <path d="M3.2 7.6a4.8 4.8 0 0 0 9.6 0M8 12.4v2.2M5.6 14.6h4.8" fill="none" stroke="currentColor" stroke-width="1.4"
          stroke-linecap="round"/>
  {:else if name === "micoff"}
    <rect x="5.4" y="1.3" width="5.2" height="8.6" rx="2.6" fill="currentColor" opacity="0.55"/>
    <path d="M3.2 7.6a4.8 4.8 0 0 0 9.6 0M8 12.4v2.2M5.6 14.6h4.8" fill="none" stroke="currentColor" stroke-width="1.4"
          stroke-linecap="round" opacity="0.55"/>
    <path d="M2.2 1.8l11.6 12.4" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/>
  {:else if name === "back"}
    <path d="M10 3 5 8l5 5" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"
          stroke-linejoin="round"/>
  {:else if name === "large"}
    <path d="M9.5 2H14v4.5M14 2 9.4 6.6M6.5 14H2V9.5M2 14l4.6-4.6" fill="none" stroke="currentColor" stroke-width="1.5"
          stroke-linecap="round" stroke-linejoin="round"/>
  {:else if name === "docked"}
    <rect x="1.5" y="2.5" width="13" height="11" rx="1.8" fill="none" stroke="currentColor" stroke-width="1.3"/>
    <rect x="9.4" y="4.4" width="3.4" height="7.2" rx=".7" fill="currentColor"/>
  {:else if name === "pin"}
    <path d="M5.6 2h4.8M6.4 2v4.2L4.2 9.4h7.6L9.6 6.2V2M8 9.4V14" fill="none" stroke="currentColor" stroke-width="1.4"
          stroke-linecap="round" stroke-linejoin="round"/>
  {:else if name === "minimize"}
    <path d="M3.5 8h9" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/>
  {:else if name === "hide"}
    <path d="m4 4 8 8M12 4l-8 8" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/>
  {:else if name === "stop"}
    <rect x="3.5" y="3.5" width="9" height="9" rx="1.8" fill="currentColor"/>
  {:else if name === "new"}
    <path d="M13 9.2V13c0 .6-.4 1-1 1H3c-.6 0-1-.4-1-1V4c0-.6.4-1 1-1h3.8" fill="none" stroke="currentColor"
          stroke-width="1.3" stroke-linecap="round"/>
    <path d="m11.6 1.7 2.7 2.7-6.1 6.1-3.3.6.6-3.3z" fill="none" stroke="currentColor" stroke-width="1.3"
          stroke-linejoin="round"/>
  {:else if name === "circle"}
    <circle cx="8" cy="8" r="6.3" fill="none" stroke="currentColor" stroke-width="1.3"/>
  {:else if name === "update"}
    <circle cx="8" cy="8" r="6.4" fill="none" stroke="currentColor" stroke-width="1.3"/>
    <path d="M8 4.6v6.2M5.3 8.3 8 11l2.7-2.7" fill="none" stroke="currentColor" stroke-width="1.4"
          stroke-linecap="round" stroke-linejoin="round"/>
  {:else if name === "quit"}
    <path d="M5.2 4.1a5.4 5.4 0 1 0 5.6 0" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>
    <path d="M8 1.8v5.4" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>
  {:else if name === "updown"}
    <path d="m5 6.2 3-3 3 3M5 9.8l3 3 3-3" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"
          stroke-linejoin="round"/>
  {:else if name === "folder"}
    <path d="M1.8 4.2c0-.7.5-1.2 1.2-1.2h3.2l1.5 1.6H13c.7 0 1.2.5 1.2 1.2v6.9c0 .7-.5 1.2-1.2 1.2H3c-.7 0-1.2-.5-1.2-1.2z"
          fill="currentColor"/>
  {:else if name === "check"}
    <path d="m3.2 8.4 3.1 3.1 6.5-7" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"
          stroke-linejoin="round"/>
  {:else if name === "chevron"}
    <path d="m6 3.5 4.5 4.5L6 12.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"
          stroke-linejoin="round"/>
  {/if}
</svg>

<style>
  svg {
    flex: none;
    display: block;
  }
  .mark {
    stroke: var(--white);
  }
  .spot {
    fill: var(--white);
  }
</style>
