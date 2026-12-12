<script lang="ts">
  // Download/upload chart: area or bars, together or as two graphs.
  import uPlot from "uplot";
  import { onDestroy } from "svelte";

  interface Series { label: string; color: string; values: number[] }
  interface Props {
    xs: number[];
    series: Series[];
    style?: "area" | "bars" | "text";
    split?: boolean;
    height?: number;
    /** x values are local wall-clock seconds (show them as UTC). */
    wall?: boolean;
    yFormat?: (v: number) => string;
  }
  let { xs, series, style = "area", split = false, height = 240, wall = false, yFormat = (v) => String(v) }: Props = $props();

  let host: HTMLDivElement;
  let plots: uPlot[] = [];
  let width = $state(600);
  let shapeKey = "";

  function css(name: string) {
    return getComputedStyle(document.documentElement).getPropertyValue(name).trim() || "#888";
  }

  /** Short x-axis label: seconds for live charts, hours for a day, dates for longer. */
  function xLabel(v: number, span: number): string {
    const d = new Date(v * 1000);
    const h = wall ? d.getUTCHours() : d.getHours();
    const m = wall ? d.getUTCMinutes() : d.getMinutes();
    const s = wall ? d.getUTCSeconds() : d.getSeconds();
    const p = (n: number) => String(n).padStart(2, "0");
    if (span <= 3600) return `${p(h)}:${p(m)}${span <= 900 ? ":" + p(s) : ""}`;
    if (span <= 2 * 86400) return `${p(h)}:${p(m)}`;
    const day = wall ? d.getUTCDate() : d.getDate();
    const mon = (wall ? d.getUTCMonth() : d.getMonth());
    const months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    return span > 120 * 86400 ? `${months[mon]}` : `${day} ${months[mon]}`;
  }

  function makeOpts(ss: Series[], h: number): uPlot.Options {
    const grid = css("--grid");
    const text = css("--muted");
    const bars = style === "bars";
    return {
      width,
      height: h,
      legend: { show: false },
      cursor: { points: { size: 6 }, drag: { x: false, y: false } },
      tzDate: wall ? (ts: number) => uPlot.tzDate(new Date(ts * 1000), "Etc/UTC") : undefined,
      scales: { x: { time: true }, y: { range: (_u, _min, max) => [0, Math.max(max * 1.1, 1024)] } },
      axes: [
        {
          stroke: text, grid: { stroke: grid, width: 1 }, ticks: { show: false }, font: "11px Segoe UI",
          values: (_u, splits) => {
            const span = xs.length > 1 ? xs[xs.length - 1] - xs[0] : 0;
            return splits.map((v) => xLabel(v, span));
          },
        },
        {
          stroke: text, grid: { stroke: grid, width: 1 }, ticks: { show: false }, size: 74, font: "11px Segoe UI",
          values: (_u, vals) => vals.map((v) => yFormat(v)),
        },
      ],
      series: [
        {},
        ...ss.map((s) => ({
          label: s.label,
          stroke: s.color,
          width: bars ? 0 : 1.6,
          fill: s.color + (bars ? "e0" : "40"),
          points: { show: false },
          paths: bars ? uPlot.paths.bars!({ size: [0.7, 40], gap: 1 }) : undefined,
          value: (_u: uPlot, v: number | null) => (v == null ? "–" : yFormat(v)),
        })),
      ],
    };
  }

  function build() {
    plots.forEach((p) => p.destroy());
    plots = [];
    if (!host) return;
    host.innerHTML = "";
    const groups = split ? series.map((s) => [s]) : [series];
    const h = split ? Math.round(height / 2) - 4 : height;
    for (const g of groups) {
      const el = document.createElement("div");
      host.appendChild(el);
      const data = [xs, ...g.map((s) => s.values)] as uPlot.AlignedData;
      plots.push(new uPlot(makeOpts(g, h), data, el));
    }
  }

  $effect(() => {
    // Rebuild when the shape changes, otherwise just update the data.
    const key = `${style}|${split}|${height}|${wall}|${series.map((s) => s.label + s.color).join(",")}`;
    const groups = split ? series.map((s) => [s]) : [series];
    if (key !== shapeKey || plots.length !== groups.length) {
      shapeKey = key;
      build();
    } else {
      groups.forEach((g, i) => plots[i].setData([xs, ...g.map((s) => s.values)] as uPlot.AlignedData));
    }
  });

  $effect(() => {
    const ro = new ResizeObserver(() => {
      width = Math.max(200, host.clientWidth);
      const h = split ? Math.round(height / 2) - 4 : height;
      plots.forEach((p) => p.setSize({ width, height: h }));
    });
    ro.observe(host);
    return () => ro.disconnect();
  });

  onDestroy(() => plots.forEach((p) => p.destroy()));
</script>

<div class="chart" bind:this={host}></div>

<style>
  .chart { width: 100%; display: flex; flex-direction: column; gap: 8px; }
  .chart :global(.u-over) { cursor: crosshair; }
</style>
