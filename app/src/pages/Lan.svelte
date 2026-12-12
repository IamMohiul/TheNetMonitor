<script lang="ts">
  import ServiceBanner from "../lib/ServiceBanner.svelte";
  import LiveChart from "../lib/LiveChart.svelte";
  import AppName from "../lib/AppName.svelte";
  import { live, ui } from "../lib/stores.svelte";
  import { speed } from "../lib/format";

  const bits = $derived(ui.s?.bits ?? false);
  const rows = $derived((live.snap?.apps ?? []).filter((a) => a.lan.down + a.lan.up > 0));
</script>

<h1>LAN</h1>
<p class="sub">Traffic inside your home network — file copies, printers, media streaming. It never counts as internet use.</p>

<ServiceBanner />

{#if live.snap?.source === "service"}
  <div class="grid cols-2" style="margin-bottom: 14px">
    <div class="card stat"><div class="label">LAN receive</div><div class="value down">{speed(live.snap.lan.down, bits)}</div></div>
    <div class="card stat"><div class="label">LAN send</div><div class="value up">{speed(live.snap.lan.up, bits)}</div></div>
  </div>

  <LiveChart scope="lan" title="LAN speed" />

  <div class="card" style="margin-top: 14px">
    <h2>Apps using the home network</h2>
    {#if rows.length === 0}
      <div class="empty">No LAN traffic right now.</div>
    {:else}
      <table>
        <thead><tr><th>App</th><th class="num">Receive</th><th class="num">Send</th></tr></thead>
        <tbody>
          {#each rows as a (a.path)}
            <tr>
              <td><AppName name={a.name} path={a.path} /></td>
              <td class="num down">{speed(a.lan.down, bits)}</td>
              <td class="num up">{speed(a.lan.up, bits)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  </div>
{/if}
