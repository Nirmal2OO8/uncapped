<script lang="ts">
  let { name }: { name: "pin" | "lock" | "plus" | "trash" | "folder" | "tag" | "download" | "upload" | "restore" } = $props();
</script>

<svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true" shape-rendering="crispEdges">
  {#if name === "pin"}
    <path d="M5 2h6v2h-1v4l2 2v2h-3v3H7v-3H4V10l2-2V4H5z" fill="currentColor" />
  {:else if name === "lock"}
    <path d="M5 7V5a3 3 0 0 1 6 0v2h1v7H4V7zm2 0h2V5a1 1 0 0 0-2 0z" fill="currentColor" />
  {:else if name === "plus"}
    <path d="M7 3h2v4h4v2h-4v4H7v-4H3V7h4z" fill="currentColor" />
  {:else if name === "trash"}
    <path d="M6 2h4v2h3v2H3V4h3zm-3 6h10l-1 7H4z" fill="currentColor" />
  {:else if name === "folder"}
    <path d="M2 4h5l2 2h5v7H2z" fill="currentColor" />
  {:else if name === "tag"}
    <path d="M2 2h6l6 6-6 6-6-6zm3 3v2H4v2h2v2h2v-2h2V7H9V5z" fill="currentColor" />
  {:else if name === "download"}
    <path d="M7 2h2v7h3l-4 4-4-4h3zM3 14h10v1H3z" fill="currentColor" />
  {:else if name === "upload"}
    <path d="M7 10V3H4l4-4 4 4h-3v7zM3 14h10v1H3z" fill="currentColor" />
  {:else}
    <path d="M3 7a5 5 0 1 1 1 5v-3H2v4h4v-2H4v-2h3V7zm5-4v4h4V3z" fill="currentColor" />
  {/if}
</svg>
