<!-- Who is speaking: the user (a person in white, on grey) or the assistant (Kalino's mascot, on pale teal), each on a
     square with rounded corners. -->
<script lang="ts">
  import Mascot from "./Mascot.svelte";

  let { user }: { user: boolean } = $props();
</script>

<div class={["face", { user }]} aria-hidden="true">
  {#if user}
    <svg width="17" height="17" viewBox="0 0 16 16">
      <circle class="person" cx="8" cy="5" r="3.2"/>
      <path class="person" d="M1.8 14.6c0-3.4 2.8-5.6 6.2-5.6s6.2 2.2 6.2 5.6z"/>
    </svg>
  {:else}
    <Mascot/>
  {/if}
</div>

<style>
  .face {
    flex: none;
    width: var(--avatar);
    height: var(--avatar);
    border-radius: 6px;
    background: var(--teal-pale);
    display: grid;
    place-items: center;
  }
  .user {
    background: var(--face-user);
  }
  .person {
    fill: var(--white);
  }
</style>
