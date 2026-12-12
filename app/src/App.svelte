<script lang="ts">
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { live, ui, startLive, toasts } from "./lib/stores.svelte";
  import { speed } from "./lib/format";
  import Overview from "./pages/Overview.svelte";
  import Apps from "./pages/Apps.svelte";
  import Lan from "./pages/Lan.svelte";
  import Adapters from "./pages/Adapters.svelte";
  import History from "./pages/History.svelte";
  import Reports from "./pages/Reports.svelte";
  import Plan from "./pages/Plan.svelte";
  import Settings from "./pages/Settings.svelte";

  const pages = [
    { id: "overview", label: "Overview", icon: "M3 13h4v8H3zM10 9h4v12h-4zM17 4h4v17h-4z" },
    { id: "apps", label: "Apps", icon: "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z" },
    { id: "lan", label: "LAN", icon: "M12 3v6M5 15v-3h14v3M3 15h4v6H3zM10 15h4v6h-4zM17 15h4v6h-4zM9 3h6v6H9z" },
    { id: "adapters", label: "Adapters", icon: "M2 9a15 15 0 0 1 20 0M5 12.5a10 10 0 0 1 14 0M8.5 16a5 5 0 0 1 7 0M12 20h.01" },
    { id: "history", label: "Totals & history", icon: "M12 7v5l3 3M21 12a9 9 0 1 1-9-9 9 9 0 0 1 9 9z" },
    { id: "reports", label: "Reports", icon: "M14 3H6a1 1 0 0 0-1 1v16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V8zM14 3v5h5M9 13h6M9 17h6" },
    { id: "plan", label: "Data plan", icon: "M12 3a9 9 0 1 0 9 9h-9z M15 3.5A9 9 0 0 1 20.5 9H15z" },
    { id: "settings", label: "Settings", icon: "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-2.9 1.2V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-2.9-1.2l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1A1.7 1.7 0 0 0 3 15H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.2-2.9l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1A1.7 1.7 0 0 0 9 4.6V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 2.9 1.2l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0 1.2 2.9H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z" },
  ];

  let page = $state(location.hash.slice(1) || "overview");

  function go(id: string) {
    page = id;
    history.replaceState(null, "", `#${id}`);
  }

  // Theme: follow the setting, or Windows when set to "system".
  const media = window.matchMedia("(prefers-color-scheme: dark)");
  let systemDark = $state(media.matches);
  media.addEventListener("change", (e) => (systemDark = e.matches));
  $effect(() => {
    const t = ui.s?.theme ?? "system";
    const dark = t === "dark" || (t === "system" && systemDark);
    document.documentElement.dataset.theme = dark ? "dark" : "light";
    if (ui.s) {
      document.documentElement.style.setProperty("--down", ui.s.down_color);
      document.documentElement.style.setProperty("--up", ui.s.up_color);
    }
  });

  onMount(() => {
    startLive();
    const un = listen<string>("navigate", (e) => go(e.payload));
    return () => { un.then((f) => f()); };
  });

  const bits = $derived(ui.s?.bits ?? false);
</script>

<div class="shell">
  <nav>
    <div class="brand">
      <svg viewBox="0 0 24 24" width="22" height="22"><path d="M8 3v10H5l4.5 6L14 13h-3V3z" fill="var(--down)" /><path d="M16 21V11h3l-4.5-6L10 11h3v10z" fill="var(--up)" transform="translate(1 0)" /></svg>
      <span>TheNetMonitor</span>
    </div>
    {#each pages as p}
      <button class:active={page === p.id} onclick={() => go(p.id)}>
        <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d={p.icon} /></svg>
        {p.label}
      </button>
    {/each}
    <div class="spacer"></div>
    {#if live.snap}
      <div class="now">
        <div><span class="down">↓</span> {speed(live.snap.internet.down, bits)}</div>
        <div><span class="up">↑</span> {speed(live.snap.internet.up, bits)}</div>
        <small>{live.snap.source === "service" ? "Internet only" : "All traffic (service off)"}</small>
      </div>
    {/if}
  </nav>

  <main>
    {#if page === "overview"}<Overview {go} />
    {:else if page === "apps"}<Apps />
    {:else if page === "lan"}<Lan />
    {:else if page === "adapters"}<Adapters />
    {:else if page === "history"}<History />
    {:else if page === "reports"}<Reports />
    {:else if page === "plan"}<Plan />
    {:else if page === "settings"}<Settings />
    {/if}
  </main>
</div>

<div class="toasts">
  {#each toasts.list as t (t.id)}
    <div class="toast" class:error={t.kind === "error"}>
      <span>{t.text}</span>
      {#if t.action}<button class="link" onclick={t.action.run}>{t.action.label}</button>{/if}
    </div>
  {/each}
</div>

<style>
  .shell { display: grid; grid-template-columns: 224px 1fr; height: 100%; }
  nav {
    display: flex; flex-direction: column; gap: 2px; padding: 16px 12px;
    background: var(--panel); border-right: 1px solid var(--line);
  }
  .brand { display: flex; align-items: center; gap: 10px; font-weight: 600; font-size: 15px; padding: 4px 10px 18px; }
  nav button {
    display: flex; align-items: center; gap: 12px; border: none; background: none; text-align: left;
    padding: 9px 12px; border-radius: 8px; color: var(--muted);
  }
  nav button:hover { background: var(--panel-2); color: var(--text); }
  nav button.active { background: color-mix(in srgb, var(--accent) 12%, transparent); color: var(--accent); font-weight: 500; }
  .now { padding: 12px; border-radius: 10px; background: var(--panel-2); font-variant-numeric: tabular-nums; font-weight: 600; display: grid; gap: 2px; }
  .now small { color: var(--muted); font-weight: 400; margin-top: 4px; }
  main { overflow-y: auto; padding: 28px 32px 40px; }
  .toasts { position: fixed; right: 20px; bottom: 20px; display: grid; gap: 8px; z-index: 10; }
  .toast {
    display: flex; gap: 14px; align-items: center; padding: 11px 16px; border-radius: 10px;
    background: var(--text); color: var(--bg); box-shadow: 0 6px 24px rgb(0 0 0 / 0.2); max-width: 460px;
  }
  .toast.error { background: var(--bad); color: white; }
  .toast .link { color: inherit; text-decoration: underline; }
</style>
