<script lang="ts">
  import { api, type ServiceInfo, type UiSettings } from "../lib/api";
  import { ui, saveUi, live, toast, errorText } from "../lib/stores.svelte";

  let service = $state<ServiceInfo | null>(null);
  let installing = $state(false);

  async function refresh() {
    service = await api.serviceStatus();
  }
  $effect(() => { refresh(); });

  function set<K extends keyof UiSettings>(k: K, v: UiSettings[K]) {
    saveUi({ [k]: v } as Partial<UiSettings>).catch((e) => toast(errorText(e), "error"));
  }

  async function install() {
    installing = true;
    try {
      service = await api.installService();
      toast("Background service installed.");
    } catch (e) {
      toast(errorText(e), "error");
    } finally {
      installing = false;
    }
  }
</script>

<h1>Settings</h1>
<p class="sub">Taskbar widget, appearance and startup.</p>

{#if ui.s}
  {@const s = ui.s}
  <div class="grid cols-2">
    <div class="card stack">
      <h2 style="margin: 0">Taskbar widget</h2>
      <label class="check"><input type="checkbox" checked={s.widget_enabled} onchange={(e) => set("widget_enabled", e.currentTarget.checked)} /><div>Show download and upload speed on the taskbar<small>Drag it anywhere; point at it to see this month's usage and the apps online now.</small></div></label>
      <label class="check"><input type="checkbox" checked={s.click_through} onchange={(e) => set("click_through", e.currentTarget.checked)} /><div>Let clicks pass through<small>Clicks go to whatever is underneath. Turn off from the tray icon menu.</small></div></label>
      <label class="field"><span>Background opacity · {s.opacity}%</span><input type="range" min="0" max="100" value={s.opacity} oninput={(e) => set("opacity", Number(e.currentTarget.value))} /></label>
      <div class="field">
        <span>Graph</span>
        <div class="row wrap">
          <div class="seg">
            <button class:on={s.widget_graph === "text"} onclick={() => set("widget_graph", "text")}>Numbers only</button>
            <button class:on={s.widget_graph === "area"} onclick={() => set("widget_graph", "area")}>Area</button>
            <button class:on={s.widget_graph === "bars"} onclick={() => set("widget_graph", "bars")}>Bars</button>
          </div>
          <div class="seg">
            <button class:on={!s.widget_split} onclick={() => set("widget_split", false)}>Together</button>
            <button class:on={s.widget_split} onclick={() => set("widget_split", true)}>Two graphs</button>
          </div>
        </div>
      </div>
      <label class="field"><span>Text size · {s.font_size}</span><input type="range" min="9" max="16" step="0.5" value={s.font_size} oninput={(e) => set("font_size", Number(e.currentTarget.value))} /></label>
      <label class="check"><input type="checkbox" checked={s.hide_on_fullscreen} onchange={(e) => set("hide_on_fullscreen", e.currentTarget.checked)} /><div>Hide during full-screen games, videos and presentations</div></label>
      <div><button onclick={() => set("custom_position", null)} disabled={!s.custom_position}>Move back next to the clock</button></div>
    </div>

    <div class="stack">
      <div class="card stack">
        <h2 style="margin: 0">Appearance</h2>
        <div class="field">
          <span>Theme</span>
          <div class="seg">
            {#each [["system", "Windows"], ["light", "Light"], ["dark", "Dark"]] as [id, l]}
              <button class:on={s.theme === id} onclick={() => set("theme", id)}>{l}</button>
            {/each}
          </div>
        </div>
        <div class="field">
          <span>Speed units</span>
          <div class="seg">
            <button class:on={!s.bits} onclick={() => set("bits", false)}>Bytes (MB/s)</button>
            <button class:on={s.bits} onclick={() => set("bits", true)}>Bits (Mb/s)</button>
          </div>
        </div>
        <div class="row">
          <label class="row small"><input type="color" value={s.down_color} onchange={(e) => set("down_color", e.currentTarget.value)} /> Download colour</label>
          <label class="row small"><input type="color" value={s.up_color} onchange={(e) => set("up_color", e.currentTarget.value)} /> Upload colour</label>
        </div>
      </div>

      <div class="card stack">
        <h2 style="margin: 0">Startup</h2>
        <label class="check"><input type="checkbox" checked={s.autostart} onchange={(e) => set("autostart", e.currentTarget.checked)} /><div>Start with Windows<small>The widget appears when you sign in. Usage is recorded by the background service even before that.</small></div></label>
      </div>

      <div class="card stack">
        <h2 style="margin: 0">Background service</h2>
        {#if service}
          <p>
            {#if service.running}<span style="color: var(--ok)">● Running</span>{live.snap?.service_version ? ` · version ${live.snap.service_version}` : ""}
            {:else if service.installed}<span style="color: var(--warn)">● Installed but not running</span>
            {:else}<span style="color: var(--bad)">● Not installed</span>{/if}
          </p>
          <p class="small muted">Measures each app's internet and LAN traffic, keeps the history, writes scheduled reports and enforces the data plan. It starts with Windows and restarts itself if it ever stops.</p>
          {#if !service.running}
            <div><button class="primary" disabled={installing || !service.exe_found} onclick={install}>{installing ? "Installing…" : service.installed ? "Repair service" : "Install service"}</button></div>
            {#if !service.exe_found}<p class="small" style="color: var(--bad)">netmon-service.exe is missing next to the app.</p>{/if}
          {/if}
        {/if}
      </div>
    </div>
  </div>
{/if}
