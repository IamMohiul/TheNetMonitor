<script lang="ts">
  // Live speed chart with a time window and the style switches.
  import Chart from "./Chart.svelte";
  import { live, ui, saveUi } from "./stores.svelte";
  import { speed } from "./format";

  let { scope = "internet", title = "Live speed" }: { scope?: "internet" | "lan"; title?: string } = $props();

  let windowSecs = $state(120);
  const bits = $derived(ui.s?.bits ?? false);
  const style = $derived(ui.s?.chart_style === "bars" ? "bars" : "area");
  const split = $derived(ui.s?.chart_split ?? false);

  const points = $derived(live.series.slice(-windowSecs));
  const xs = $derived(points.map((p) => p.ts));
  const series = $derived([
    { label: "Download", color: ui.s?.down_color ?? "#3b9cff", values: points.map((p) => p[scope].down) },
    { label: "Upload", color: ui.s?.up_color ?? "#ff9f43", values: points.map((p) => p[scope].up) },
  ]);
</script>

<div class="card">
  <div class="row between wrap" style="margin-bottom: 12px">
    <h2 style="margin: 0">{title}</h2>
    <div class="row wrap">
      <div class="seg">
        {#each [[60, "1 min"], [120, "2 min"], [300, "5 min"], [900, "15 min"]] as [s, l]}
          <button class:on={windowSecs === s} onclick={() => (windowSecs = s as number)}>{l}</button>
        {/each}
      </div>
      <div class="seg">
        <button class:on={style === "area"} onclick={() => saveUi({ chart_style: "area" })}>Area</button>
        <button class:on={style === "bars"} onclick={() => saveUi({ chart_style: "bars" })}>Bars</button>
      </div>
      <div class="seg">
        <button class:on={!split} onclick={() => saveUi({ chart_split: false })}>Together</button>
        <button class:on={split} onclick={() => saveUi({ chart_split: true })}>Two graphs</button>
      </div>
    </div>
  </div>
  {#if xs.length > 1}
    <Chart {xs} {series} {style} {split} height={260} yFormat={(v) => speed(v, bits)} />
  {:else}
    <div class="empty">Collecting data…</div>
  {/if}
  <div class="row small muted" style="margin-top: 8px; gap: 18px">
    <span><span class="down">■</span> Download</span>
    <span><span class="up">■</span> Upload</span>
  </div>
</div>
