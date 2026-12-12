<script lang="ts">
  import Chart from "../lib/Chart.svelte";
  import AppName from "../lib/AppName.svelte";
  import { api, type Bucket, type TimelinePoint, type UsageRow } from "../lib/api";
  import { ui, live, errorText } from "../lib/stores.svelte";
  import { addDays, addMonths, bytes, dateInput, localIso, startOfDay, startOfMonth } from "../lib/format";
  import { exportPeriod } from "../lib/export";

  let exporting = $state(false);
  async function doExport(format: "xlsx" | "pdf") {
    exporting = true;
    const title = mode === "hour" ? "Hourly report" : mode === "day" ? "Daily report" : "Monthly report";
    try { await exportPeriod(range.from, range.to, title, format); } finally { exporting = false; }
  }

  type Mode = "hour" | "day" | "month";
  let mode = $state<Mode>("day");
  let anchor = $state(new Date());
  let rows = $state<UsageRow[]>([]);
  let timeline = $state<TimelinePoint[]>([]);
  let error = $state("");
  let loading = $state(false);

  const range = $derived.by(() => {
    if (mode === "hour") {
      const s = new Date(anchor.getFullYear(), anchor.getMonth(), anchor.getDate(), anchor.getHours());
      return { from: s, to: new Date(s.getTime() + 3600_000), bucket: "minute" as Bucket };
    }
    if (mode === "day") {
      const s = startOfDay(anchor);
      return { from: s, to: addDays(s, 1), bucket: "hour" as Bucket };
    }
    const s = startOfMonth(anchor);
    return { from: s, to: addMonths(s, 1), bucket: "day" as Bucket };
  });

  const label = $derived.by(() => {
    const f = range.from;
    if (mode === "hour") return f.toLocaleString(undefined, { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" }) + " – " + range.to.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
    if (mode === "day") return f.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long", year: "numeric" });
    return f.toLocaleDateString(undefined, { month: "long", year: "numeric" });
  });

  function step(n: number) {
    const a = new Date(anchor);
    if (mode === "hour") a.setHours(a.getHours() + n);
    else if (mode === "day") a.setDate(a.getDate() + n);
    else a.setMonth(a.getMonth() + n, 1);
    anchor = a;
  }

  const serviceOn = $derived(live.snap?.source === "service");

  async function load() {
    if (!serviceOn) {
      error = "History needs the background service (see Overview).";
      return;
    }
    loading = true;
    error = "";
    try {
      const from = localIso(range.from);
      const to = localIso(range.to);
      [rows, timeline] = await Promise.all([api.usage(from, to), api.timeline(from, to, range.bucket)]);
    } catch (e) {
      error = errorText(e);
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void range;
    void serviceOn;
    load();
  });

  const totals = $derived(
    rows.reduce(
      (t, r) => ({ d: t.d + r.internet_down, u: t.u + r.internet_up, l: t.l + r.lan_down + r.lan_up }),
      { d: 0, u: 0, l: 0 },
    ),
  );
  const xs = $derived(timeline.map((p) => p.start));
  const series = $derived([
    { label: "Download", color: ui.s?.down_color ?? "#3b9cff", values: timeline.map((p) => p.internet_down) },
    { label: "Upload", color: ui.s?.up_color ?? "#ff9f43", values: timeline.map((p) => p.internet_up) },
  ]);
</script>

<h1>Totals & history</h1>
<p class="sub">How much each app used the internet in any hour, day or month.</p>

<div class="row between wrap" style="margin-bottom: 14px">
  <div class="row">
    <div class="seg">
      <button class:on={mode === "hour"} onclick={() => (mode = "hour")}>Hour</button>
      <button class:on={mode === "day"} onclick={() => (mode = "day")}>Day</button>
      <button class:on={mode === "month"} onclick={() => (mode = "month")}>Month</button>
    </div>
    <button onclick={() => step(-1)} aria-label="Previous">‹</button>
    <strong style="min-width: 260px; text-align: center">{label}</strong>
    <button onclick={() => step(1)} aria-label="Next">›</button>
  </div>
  <div class="row">
    {#if mode === "month"}
      <input type="month" value={dateInput(anchor).slice(0, 7)} onchange={(e) => { const [y, m] = e.currentTarget.value.split("-").map(Number); if (y) anchor = new Date(y, m - 1, 1); }} />
    {:else}
      <input type="date" value={dateInput(anchor)} onchange={(e) => { const [y, m, d] = e.currentTarget.value.split("-").map(Number); if (y) anchor = new Date(y, m - 1, d, anchor.getHours()); }} />
      {#if mode === "hour"}
        <select value={anchor.getHours()} onchange={(e) => { const a = new Date(anchor); a.setHours(Number(e.currentTarget.value)); anchor = a; }}>
          {#each Array.from({ length: 24 }, (_, h) => h) as h}<option value={h}>{String(h).padStart(2, "0")}:00</option>{/each}
        </select>
      {/if}
    {/if}
    <button onclick={() => (anchor = new Date())}>Now</button>
    <button disabled={exporting || !!error} onclick={() => doExport("xlsx")}>Export Excel</button>
    <button disabled={exporting || !!error} onclick={() => doExport("pdf")}>Export PDF</button>
  </div>
</div>

{#if error}
  <div class="banner">{error}</div>
{:else}
  <div class="grid cols-4" style="margin-bottom: 14px">
    <div class="card stat"><div class="label">Internet download</div><div class="value down">{bytes(totals.d)}</div></div>
    <div class="card stat"><div class="label">Internet upload</div><div class="value up">{bytes(totals.u)}</div></div>
    <div class="card stat"><div class="label">Internet total</div><div class="value">{bytes(totals.d + totals.u)}</div></div>
    <div class="card stat"><div class="label">LAN total</div><div class="value muted">{bytes(totals.l)}</div></div>
  </div>

  <div class="card" style="margin-bottom: 14px">
    <h2>Over time</h2>
    {#if xs.length > 0}
      <Chart {xs} {series} style="bars" split={ui.s?.chart_split ?? false} height={220} wall yFormat={(v) => bytes(v)} />
    {/if}
  </div>

  <div class="card">
    <h2>By app {loading ? "…" : ""}</h2>
    {#if rows.length === 0}
      <div class="empty">No usage recorded in this period.</div>
    {:else}
      <table>
        <thead><tr><th>App</th><th class="num">Download</th><th class="num">Upload</th><th class="num">Total</th><th class="num">LAN</th></tr></thead>
        <tbody>
          {#each rows as r (r.path)}
            <tr>
              <td><AppName name={r.name} path={r.path} /></td>
              <td class="num down">{bytes(r.internet_down)}</td>
              <td class="num up">{bytes(r.internet_up)}</td>
              <td class="num"><strong>{bytes(r.internet_down + r.internet_up)}</strong></td>
              <td class="num muted">{bytes(r.lan_down + r.lan_up)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  </div>
{/if}
