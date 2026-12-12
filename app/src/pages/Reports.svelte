<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import ReportView from "../lib/ReportView.svelte";
  import { api, type Bucket, type ServiceSettings } from "../lib/api";
  import { live, toast, errorText } from "../lib/stores.svelte";
  import { addDays, addMonths, dateInput, startOfDay, startOfMonth } from "../lib/format";

  type Kind = "daily" | "monthly" | "custom";
  let kind = $state<Kind>("daily");
  let day = $state(startOfDay(new Date()));
  let month = $state(startOfMonth(new Date()));
  let customFrom = $state(dateInput(addDays(new Date(), -6)));
  let customTo = $state(dateInput(new Date()));

  const parseDay = (s: string) => { const [y, m, d] = s.split("-").map(Number); return new Date(y, m - 1, d); };

  const view = $derived.by((): { from: Date; to: Date; bucket: Bucket; title: string; subtitle: string } => {
    if (kind === "daily") {
      return {
        from: day, to: addDays(day, 1), bucket: "hour", title: "Daily report",
        subtitle: day.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long", year: "numeric" }),
      };
    }
    if (kind === "monthly") {
      return {
        from: month, to: addMonths(month, 1), bucket: "day", title: "Monthly report",
        subtitle: month.toLocaleDateString(undefined, { month: "long", year: "numeric" }),
      };
    }
    let from = parseDay(customFrom), last = parseDay(customTo);
    if (last < from) [from, last] = [last, from];
    const to = addDays(last, 1);
    const days = Math.round((to.getTime() - from.getTime()) / 86400_000);
    const fmt = (d: Date) => d.toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
    return {
      from, to, bucket: days <= 2 ? "hour" : days <= 92 ? "day" : "month", title: "Usage report",
      subtitle: `${fmt(from)} – ${fmt(last)}`,
    };
  });

  function step(n: number) {
    if (kind === "daily") day = addDays(day, n);
    else if (kind === "monthly") month = addMonths(month, n);
  }

  const isCurrent = $derived(
    (kind === "daily" && day.getTime() === startOfDay(new Date()).getTime()) ||
      (kind === "monthly" && month.getTime() === startOfMonth(new Date()).getTime()),
  );
  const serviceOn = $derived(live.snap?.source === "service");
  // Scheduled reports (written by the service)
  let settings = $state<ServiceSettings | null>(null);
  let saving = $state(false);
  $effect(() => {
    if (live.snap?.source === "service" && !settings) {
      api.serviceSettings().then((s) => (settings = s)).catch(() => {});
    }
  });

  async function pickFolder() {
    const dir = await open({ directory: true });
    if (typeof dir === "string" && settings) settings.reports.folder = dir;
  }

  async function saveSchedule() {
    if (!settings) return;
    saving = true;
    try {
      settings = await api.setServiceSettings(settings, null);
      toast("Schedule saved.");
    } catch (e) {
      toast(errorText(e), "error");
    } finally {
      saving = false;
    }
  }

  async function runNow() {
    if (!settings) return;
    try {
      await api.setServiceSettings(settings, null);
      const files = await api.runReportNow();
      if (files.length) toast(`Report written: ${files[0]}`, "ok", { label: "Show", run: () => api.reveal(files[0]) });
    } catch (e) {
      toast(errorText(e), "error");
    }
  }
</script>

<h1>Reports</h1>
<p class="sub">See daily and monthly reports here, export them to Excel or PDF, or have them written on a schedule.</p>

<div class="row between wrap" style="margin-bottom: 14px">
  <div class="row">
    <div class="seg">
      <button class:on={kind === "daily"} onclick={() => (kind = "daily")}>Daily</button>
      <button class:on={kind === "monthly"} onclick={() => (kind = "monthly")}>Monthly</button>
      <button class:on={kind === "custom"} onclick={() => (kind = "custom")}>Custom range</button>
    </div>
    {#if kind !== "custom"}
      <button onclick={() => step(-1)} aria-label="Previous">‹</button>
      <button onclick={() => step(1)} aria-label="Next" disabled={isCurrent}>›</button>
    {/if}
  </div>
  <div class="row">
    {#if kind === "daily"}
      <input type="date" value={dateInput(day)} max={dateInput(new Date())} onchange={(e) => { if (e.currentTarget.value) day = parseDay(e.currentTarget.value); }} />
      <button onclick={() => (day = startOfDay(new Date()))}>Today</button>
    {:else if kind === "monthly"}
      <input type="month" value={dateInput(month).slice(0, 7)} onchange={(e) => { const [y, m] = e.currentTarget.value.split("-").map(Number); if (y) month = new Date(y, m - 1, 1); }} />
      <button onclick={() => (month = startOfMonth(new Date()))}>This month</button>
    {:else}
      <label class="row small muted">From <input type="date" bind:value={customFrom} /></label>
      <label class="row small muted">To <input type="date" bind:value={customTo} /></label>
    {/if}
  </div>
</div>

{#if !serviceOn}
  <div class="card empty" style="margin-bottom: 14px">Reports need the background service (see Overview).</div>
{:else}
  <div style="margin-bottom: 14px">
    <ReportView from={view.from} to={view.to} bucket={view.bucket} title={view.title} subtitle={view.subtitle} />
  </div>
{/if}
<div class="card">
  <h2>Scheduled reports</h2>
  {#if !settings}
    <div class="empty">Needs the background service.</div>
  {:else}
    <div class="stack">
      <label class="check">
        <input type="checkbox" bind:checked={settings.reports.enabled} />
        <div>Write reports automatically<small>Written shortly after each period ends, even when this window is closed.</small></div>
      </label>
      <div class="grid cols-2">
        <label class="field">
          <span>How often</span>
          <select bind:value={settings.reports.frequency}>
            <option value="daily">Every day (yesterday)</option>
            <option value="weekly">Every week (last Monday–Sunday)</option>
            <option value="monthly">Every month (last month)</option>
          </select>
        </label>
        <label class="field">
          <span>Format</span>
          <select bind:value={settings.reports.format}>
            <option value="xlsx">Excel</option>
            <option value="pdf">PDF</option>
            <option value="both">Excel and PDF</option>
          </select>
        </label>
      </div>
      <div class="field">
        <span>Save to folder</span>
        <div class="row">
          <input style="flex: 1" placeholder="C:\Users\Public\Documents\TheNetMonitor Reports" bind:value={settings.reports.folder} />
          <button onclick={pickFolder}>Browse…</button>
        </div>
      </div>
      <label class="check">
        <input type="checkbox" bind:checked={settings.reports.email} />
        <div>Also email the report<small>Uses the email settings on the Data plan page.</small></div>
      </label>
      <div class="row">
        <button class="primary" disabled={saving} onclick={saveSchedule}>Save</button>
        <button onclick={runNow}>Write the last report now</button>
      </div>
    </div>
  {/if}
</div>
