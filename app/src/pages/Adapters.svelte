<script lang="ts">
  import { live, ui } from "../lib/stores.svelte";
  import { bytes, speed } from "../lib/format";

  const bits = $derived(ui.s?.bits ?? false);
  const adapters = $derived(live.snap?.adapters ?? []);
  const kindLabel: Record<string, string> = { wifi: "Wi-Fi", ethernet: "Ethernet", mobile: "Mobile", vpn: "VPN / virtual", other: "Virtual" };

  function link(bps: number) {
    if (!bps) return "";
    if (bps >= 1e9) return `${(bps / 1e9).toFixed(bps % 1e9 ? 1 : 0)} Gbps link`;
    return `${Math.round(bps / 1e6)} Mbps link`;
  }
</script>

<h1>Adapters</h1>
<p class="sub">Every connected adapter — Wi-Fi, Ethernet, mobile and VPN. These counters include LAN traffic.</p>

{#if adapters.length === 0}
  <div class="card empty">No connected adapters.</div>
{:else}
  <div class="grid cols-2">
    {#each adapters as a (a.id)}
      <div class="card">
        <div class="row between">
          <h2 style="margin: 0">{a.name}</h2>
          <span class="badge">{kindLabel[a.kind] ?? a.kind}</span>
        </div>
        <p class="small muted" style="margin: 4px 0 14px">{a.description} {link(a.link_speed) ? "· " + link(a.link_speed) : ""}</p>
        <div class="grid cols-2">
          <div class="stat"><div class="label">Download</div><div class="value down" style="font-size: 20px">{speed(a.rate.down, bits)}</div></div>
          <div class="stat"><div class="label">Upload</div><div class="value up" style="font-size: 20px">{speed(a.rate.up, bits)}</div></div>
        </div>
        <p class="small muted" style="margin-top: 12px">Since connected: ↓ {bytes(a.total_down)} · ↑ {bytes(a.total_up)}</p>
      </div>
    {/each}
  </div>
{/if}
