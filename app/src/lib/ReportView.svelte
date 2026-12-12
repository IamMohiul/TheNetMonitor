<script lang="ts">
  // A usage report shown in the app: totals, chart, breakdown over time and per app.
  import Chart from "./Chart.svelte";
  import AppName from "./AppName.svelte";
  import { api, type Bucket, type TimelinePoint, type UsageRow } from "./api";
  import { ui, errorText } from "./stores.svelte";
  import { bytes, localIso, wallToDate } from "./format";
  import { exportPeriod } from "./export";

  interface Props { from: Date; to: Date; bucket: Bucket; title: string; subtitle: string }
  let { from, to, bucket, title, subtitle }: Props = $props();

  let rows = $state<UsageRow[]>([]);
  let timeline = $state<TimelinePoint[]>([]);
  let error = $state("");
  let loading = $state(true);
  let exporting = $state<"" | "xlsx" | "pdf">("");
  let showAllRows = $state(false);

  $effect(() => {
    const f = localIso(from), t = localIso(to), b = bucket;
    loading = true;
    error = "";
    Promise.all([api.usage(f, t), api.timeline(f, t, b)])
      .then(([u, tl]) => { rows = u; timeline = tl; })
      .catch((e) => { error = errorText(e); rows = []; timeline = []; })
      .finally(() => (loading = false));
  });

  const totals = $derived(
    rows.reduce((s, r) => ({ d: s.d + r.internet_down, u: s.u + r.internet_up, l: s.l + r.lan_down + r.lan_up }), { d: 0, u: 0, l: 0 }),
  );
  const busiest = $derived(
    timeline.reduce<TimelinePoint | null>((m, p) => (!m || p.internet_down + p.internet_up > m.internet_down + m.internet_up ? p : m), null),
  );
  const xs = $derived(timeline.map((p) => p.start));
  const series = $derived([
    { label: "Download", color: ui.s?.down_color ?? "#3b9cff", values: timeline.map((p) => p.internet_down) },
    { label: "Upload", color: ui.s?.up_color ?? "#ff9f43", values: timeline.map((p) => p.internet_up) },
  ]);
  const visibleTimeline = $derived(showAllRows ? timeline : timeline.filter((p) => p.internet_down + p.internet_up + p.lan_down + p.lan_up > 0));

  function timeLabel(p: TimelinePoint): string {
    const d = wallToDate(p.start);
    if (bucket === "minute") return d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
    if (bucket === "hour") {
      const end = new Date(d.getTime() + 3600_000);
      const hm = (x: Date) => `${String(x.getHours()).padStart(2, "0")}:00`;
      return `${hm(d)}–${hm(end) === "00:00" ? "24:00" : hm(end)}`;
    }
    if (bucket === "day") return d.toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" });
    return d.toLocaleDateString(undefined, { month: "long", year: "numeric" });
  }

  async function doExport(format: "xlsx" | "pdf") {
    exporting = format;
    try { await exportPeriod(from, to, title, format); } finally { exporting = ""; }
  }

  const unitWord = $derived(bucket === "hour" ? "hour" : bucket === "day" ? "day" : bucket === "month" ? "month" : "minute");
</script>

<div class="card report">
  <div class="row between wrap head">
    <div>
      <h2 style="margin: 0">{title}</h2>
      <p class="small muted">{subtitle}</p>
    </div>
    <div class="row">
      <button disabled={!!exporting || loading} onclick={() => doExport("xlsx")}>{exporting === "xlsx" ? "Exporting…" : "Export Excel"}</button>
      <button disabled={!!exporting || loading} onclick={() => doExport("pdf")}>{exporting === "pdf" ? "Exporting…" : "Export PDF"}</button>
    </div>
  </div>

  {#if error}
    <div class="banner">{error}</div>
  {:else}
    <div class="grid cols-4 summary">
      <div class="stat"><div class="label">Internet download</div><div class="value down">{bytes(totals.d)}</div></div>
      <div class="stat"><div class="label">Internet upload</div><div class="value up">{bytes(totals.u)}</div></div>
      <div class="stat"><div class="label">Internet total</div><div class="value">{bytes(totals.d + totals.u)}</div></div>
      <div class="stat">
        <div class="label">Busiest {unitWord}</div>
        <div class="value" style="font-size: 18px">{busiest && busiest.internet_down + busiest.internet_up > 0 ? timeLabel(busiest) : "—"}</div>
        {#if busiest && busiest.internet_down + busiest.internet_up > 0}<div class="hint">{bytes(busiest.internet_down + busiest.internet_up)}</div>{/if}
      </div>
    </div>

    {#if xs.length > 0}
      <Chart {xs} {series} style="bars" split={ui.s?.chart_split ?? false} height={200} wall yFormat={(v) => bytes(v)} />
    {/if}

    <div class="tables">
      <div>
        <div class="row between">
          <h3>By {unitWord}</h3>
          <label class="row small muted"><input type="checkbox" bind:checked={showAllRows} /> Show empty</label>
        </div>
        {#if visibleTimeline.length === 0}
          <div class="empty">{loading ? "Loading…" : "No usage in this period."}</div>
        {:else}
          <table>
            <thead><tr><th>Time</th><th class="num">Down</th><th class="num">Up</th><th class="num">Total</th><th class="num">LAN</th></tr></thead>
            <tbody>
              {#each visibleTimeline as p (p.start)}
                <tr class:dim={p.internet_down + p.internet_up === 0}>
                  <td>{timeLabel(p)}</td>
                  <td class="num down">{bytes(p.internet_down)}</td>
                  <td class="num up">{bytes(p.internet_up)}</td>
                  <td class="num"><strong>{bytes(p.internet_down + p.internet_up)}</strong></td>
                  <td class="num muted">{bytes(p.lan_down + p.lan_up)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        {/if}
      </div>
      <div>
        <h3>By app</h3>
        {#if rows.length === 0}
          <div class="empty">{loading ? "Loading…" : "No usage in this period."}</div>
        {:else}
          <table>
            <thead><tr><th>App</th><th class="num">Down</th><th class="num">Up</th><th class="num">Total</th></tr></thead>
            <tbody>
              {#each rows as r (r.path)}
                <tr>
                  <td><AppName name={r.name} path={r.path} /></td>
                  <td class="num down">{bytes(r.internet_down)}</td>
                  <td class="num up">{bytes(r.internet_up)}</td>
                  <td class="num"><strong>{bytes(r.internet_down + r.internet_up)}</strong></td>
                </tr>
              {/each}
            </tbody>
          </table>
        {/if}
      </div>
    </div>
  {/if}
</div>

<style>
  .head { margin-bottom: 16px; }
  .summary { margin-bottom: 16px; }
  .tables { margin-top: 18px; display: grid; gap: 18px; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); align-items: start; }
  @media (max-width: 1250px) { .tables { grid-template-columns: 1fr; } }
  h3 { font-size: 13px; font-weight: 600; margin: 0 0 8px; }
  tr.dim td { color: var(--muted); }
  .tables td, .tables th { white-space: nowrap; padding: 7px 8px; }
  .tables :global(.app-cell .names div) { max-width: 230px; }
  .report :global(.app-cell .path) { max-width: 220px; }
</style>
