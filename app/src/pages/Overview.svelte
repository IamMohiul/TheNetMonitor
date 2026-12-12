<script lang="ts">
  import LiveChart from "../lib/LiveChart.svelte";
  import ServiceBanner from "../lib/ServiceBanner.svelte";
  import AppName from "../lib/AppName.svelte";
  import { live, ui } from "../lib/stores.svelte";
  import { bytes, speed } from "../lib/format";

  let { go }: { go: (page: string) => void } = $props();
  const bits = $derived(ui.s?.bits ?? false);
  const snap = $derived(live.snap);
  const plan = $derived(snap?.plan);
  const top = $derived((snap?.apps ?? []).filter((a) => a.internet.down + a.internet.up > 0).slice(0, 6));
  const pct = $derived(plan && plan.limit > 0 ? Math.min(100, (plan.used / plan.limit) * 100) : 0);
  const planColor = $derived(
    plan?.state === "reached" ? "var(--bad)" : plan?.state === "warning" || plan?.state === "on_track" ? "var(--warn)" : "var(--down)",
  );
</script>

<h1>Overview</h1>
<p class="sub">Internet traffic only. Copies to other computers at home are on the LAN page.</p>

<ServiceBanner />

{#if snap}
  <div class="grid cols-4" style="margin-bottom: 14px">
    <div class="card stat">
      <div class="label">Download now</div>
      <div class="value down">{speed(snap.internet.down, bits)}</div>
    </div>
    <div class="card stat">
      <div class="label">Upload now</div>
      <div class="value up">{speed(snap.internet.up, bits)}</div>
    </div>
    <div class="card stat">
      <div class="label">{plan?.enabled ? "This billing period" : "This month"}</div>
      <div class="value">{bytes((plan?.down ?? 0) + (plan?.up ?? 0))}</div>
      <div class="hint">↓ {bytes(plan?.down ?? 0)} · ↑ {bytes(plan?.up ?? 0)}</div>
    </div>
    <button class="card stat plan" onclick={() => go("plan")}>
      <div class="label">Data plan</div>
      {#if plan?.enabled}
        <div class="value">{pct.toFixed(0)}%</div>
        <div class="progress" style="margin-top: 8px"><div style="width: {pct}%; background: {planColor}"></div></div>
        <div class="hint">{bytes(plan.used)} of {bytes(plan.limit)}{plan.state === "on_track" ? " · on track to go over" : ""}</div>
      {:else}
        <div class="value muted" style="font-size: 16px; padding-top: 6px">No limit set</div>
        <div class="hint">Set one to get warnings</div>
      {/if}
    </button>
  </div>

  <LiveChart />

  <div class="card" style="margin-top: 14px">
    <div class="row between" style="margin-bottom: 6px">
      <h2 style="margin: 0">Apps online now</h2>
      <button class="link" onclick={() => go("apps")}>All apps →</button>
    </div>
    {#if top.length === 0}
      <div class="empty">{snap.source === "service" ? "No apps are using the internet right now." : "Needs the background service."}</div>
    {:else}
      <table>
        <thead><tr><th>App</th><th class="num">Download</th><th class="num">Upload</th></tr></thead>
        <tbody>
          {#each top as a (a.path)}
            <tr>
              <td><AppName name={a.name} path={a.path} /></td>
              <td class="num down">{speed(a.internet.down, bits)}</td>
              <td class="num up">{speed(a.internet.up, bits)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  </div>
{/if}

<style>
  .plan { text-align: left; font: inherit; }
</style>
