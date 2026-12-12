<script lang="ts">
  import { appIcon } from "./format";
  let { name, path }: { name: string; path: string } = $props();
</script>

<div class="app-cell" title={path}>
  <div class="avatar">{appIcon(name)}</div>
  <div class="names">
    <div>{name}</div>
    {#if path && path !== name}<div class="path">{path}</div>{/if}
  </div>
</div>
