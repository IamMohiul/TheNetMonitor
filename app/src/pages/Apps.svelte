<script lang="ts">
  import ServiceBanner from "../lib/ServiceBanner.svelte";
  import AppName from "../lib/AppName.svelte";
  import { live, ui } from "../lib/stores.svelte";
  import { speed } from "../lib/format";
  import type { AppRate } from "../lib/api";

  type Key = "name" | "down" | "up" | "lan";
  let sortKey = $state<Key>("down");
  let filter = $state("");
  let showIdle = $state(false);
  const bits = $derived(ui.s?.bits ?? false);

  const value = (a: AppRate, k: Key) =>
    k === "down" ? a.internet.down : k === "up" ? a.internet.up : k === "lan" ? a.lan.down + a.lan.up : 0;

  const rows = $derived(
    (live.snap?.apps ?? [])
      .filter((a) => showIdle || a.internet.down + a.internet.up > 0)
      .filter((a) => !filter || (a.name + a.path).toLowerCase().includes(filter.toLowerCase()))
      .sort((a, b) => (sortKey === "name" ? a.name.localeCompare(b.name) : value(b, sortKey) - value(a, sortKey))),
  );
</script>

<h1>Apps</h1>
<p class="sub">Each app's current internet speed, updated every second.</p>

<ServiceBanner />

<div class="card">
  <div class="row between wrap" style="margin-bottom: 10px">
    <input placeholder="Filter apps" bind:value={filter} style="width: 260px" />
    <label class="row small muted"><input type="checkbox" bind:checked={showIdle} /> Include apps with only LAN traffic</label>
  </div>
  {#if rows.length === 0}
    <div class="empty">
      {live.snap?.source === "service" ? "No apps are using the internet right now." : "Per-app data needs the background service."}
    </div>
  {:else}
    <table>
      <thead>
        <tr>
          <th class="sortable" onclick={() => (sortKey = "name")}>App {sortKey === "name" ? "↓" : ""}</th>
          <th class="num sortable" onclick={() => (sortKey = "down")}>Download {sortKey === "down" ? "↓" : ""}</th>
          <th class="num sortable" onclick={() => (sortKey = "up")}>Upload {sortKey === "up" ? "↓" : ""}</th>
          <th class="num sortable" onclick={() => (sortKey = "lan")}>LAN {sortKey === "lan" ? "↓" : ""}</th>
        </tr>
      </thead>
      <tbody>
        {#each rows as a (a.path)}
          <tr>
            <td><AppName name={a.name} path={a.path} /></td>
            <td class="num down">{speed(a.internet.down, bits)}</td>
            <td class="num up">{speed(a.internet.up, bits)}</td>
            <td class="num muted">{speed(a.lan.down + a.lan.up, bits)}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
</div>
