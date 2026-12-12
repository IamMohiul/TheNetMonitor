<script lang="ts">
  import { api, type ServiceSettings } from "../lib/api";
  import { live, toast, errorText } from "../lib/stores.svelte";
  import { bytes } from "../lib/format";

  let settings = $state<ServiceSettings | null>(null);
  let limitValue = $state(50);
  let limitUnit = $state<"GB" | "MB">("GB");
  let password = $state("");
  let saving = $state(false);
  let testing = $state(false);

  const serviceOn = $derived(live.snap?.source === "service");
  const plan = $derived(live.snap?.plan);
  const pct = $derived(plan && plan.limit > 0 ? Math.min(100, (plan.used / plan.limit) * 100) : 0);
  const barColor = $derived(
    plan?.state === "reached" ? "var(--bad)" : plan?.state === "warning" || plan?.state === "on_track" ? "var(--warn)" : "var(--down)",
  );

  $effect(() => {
    if (serviceOn && !settings) {
      api.serviceSettings().then((s) => {
        settings = s;
        const gb = s.plan.limit_bytes / 1024 ** 3;
        if (gb >= 1) { limitValue = +gb.toFixed(2); limitUnit = "GB"; }
        else { limitValue = Math.round(s.plan.limit_bytes / 1024 ** 2); limitUnit = "MB"; }
      }).catch((e) => toast(errorText(e), "error"));
    }
  });

  async function saveAll() {
    if (!settings) return;
    settings.plan.limit_bytes = Math.round(limitValue * (limitUnit === "GB" ? 1024 ** 3 : 1024 ** 2));
    saving = true;
    try {
      settings = await api.setServiceSettings(settings, password ? password : null);
      password = "";
      toast("Saved.");
    } catch (e) {
      toast(errorText(e), "error");
    } finally {
      saving = false;
    }
  }

  async function testEmail() {
    if (!settings) return;
    testing = true;
    try {
      settings = await api.setServiceSettings(settings, password ? password : null);
      password = "";
      await api.testEmail();
      toast(`Test email sent to ${settings.email.to}.`);
    } catch (e) {
      toast(errorText(e), "error");
    } finally {
      testing = false;
    }
  }

  async function restore() {
    try {
      await api.restoreNetwork();
      toast("Internet access restored.");
    } catch (e) {
      toast(errorText(e), "error");
    }
  }
</script>

<h1>Data plan</h1>
<p class="sub">On a hotspot or satellite plan a laptop can use a lot of data fast. Get warned before you go over.</p>

{#if !serviceOn}
  <div class="card empty">The data plan needs the background service (see Overview).</div>
{:else if settings && plan}
  {#if plan.network_blocked}
    <div class="banner bad">
      <div class="spacer"><strong>Internet access is blocked</strong><p class="small muted">The data limit was reached. Your home network still works.</p></div>
      <button class="primary" onclick={restore}>Restore internet</button>
    </div>
  {/if}

  <div class="card" style="margin-bottom: 14px">
    <div class="row between">
      <h2 style="margin: 0">This period · {plan.period_label}</h2>
      {#if plan.enabled}<span class="badge">{plan.state === "ok" ? "On track" : plan.state === "on_track" ? "Heading over" : plan.state}</span>{/if}
    </div>
    <div class="grid cols-3" style="margin: 14px 0">
      <div class="stat"><div class="label">Used</div><div class="value">{bytes(plan.used)}</div><div class="hint">↓ {bytes(plan.down)} · ↑ {bytes(plan.up)}</div></div>
      <div class="stat"><div class="label">Limit</div><div class="value">{plan.enabled ? bytes(plan.limit) : "—"}</div></div>
      <div class="stat"><div class="label">Projected by period end</div><div class="value">{bytes(plan.projected)}</div><div class="hint">Based on use so far</div></div>
    </div>
    {#if plan.enabled}
      <div class="progress"><div style="width: {pct}%; background: {barColor}"></div></div>
    {/if}
  </div>

  <div class="grid cols-2">
    <div class="card stack">
      <h2 style="margin: 0">Limit</h2>
      <label class="check"><input type="checkbox" bind:checked={settings.plan.enabled} /><div>Track a data limit</div></label>
      <div class="row">
        <label class="field" style="flex: 1"><span>Data allowance</span><input type="number" min="1" step="any" bind:value={limitValue} /></label>
        <label class="field"><span>&nbsp;</span><select bind:value={limitUnit}><option>GB</option><option>MB</option></select></label>
        <label class="field"><span>Resets on day</span><input type="number" min="1" max="28" bind:value={settings.plan.reset_day} style="width: 90px" /></label>
      </div>
      <label class="check"><input type="checkbox" bind:checked={settings.plan.count_upload} /><div>Count uploads too<small>Most plans count both directions.</small></div></label>
      <label class="field"><span>Warn at {settings.plan.warn_percent}% of the limit</span><input type="range" min="50" max="99" bind:value={settings.plan.warn_percent} /></label>
      <label class="check"><input type="checkbox" bind:checked={settings.plan.warn_on_track} /><div>Warn when I'm on track to go over<small>Compares use so far with the rest of the period.</small></div></label>

      <h2 style="margin: 10px 0 0">When the limit is reached</h2>
      <label class="check"><input type="checkbox" checked disabled /><div>Show a notification</div></label>
      <label class="check"><input type="checkbox" bind:checked={settings.plan.email_alerts} /><div>Email me (warnings too)</div></label>
      <label class="check"><input type="checkbox" bind:checked={settings.plan.cut_off} /><div>Cut off the internet<small>Blocks internet access with Windows Firewall; your home network keeps working. Undo here or at the next reset.</small></div></label>
      <label class="check"><input type="checkbox" bind:checked={settings.plan.shutdown} /><div>Shut down the computer<small>After a 60-second warning.</small></div></label>
    </div>

    <div class="card stack">
      <h2 style="margin: 0">Email</h2>
      <p class="small muted">Used for alerts and scheduled reports. For Gmail or Outlook use an app password.</p>
      <div class="row">
        <label class="field" style="flex: 1"><span>SMTP server</span><input placeholder="smtp.gmail.com" bind:value={settings.email.smtp_host} /></label>
        <label class="field"><span>Port</span><input type="number" bind:value={settings.email.smtp_port} style="width: 90px" /></label>
      </div>
      <label class="field"><span>Security</span>
        <select bind:value={settings.email.security}>
          <option value="starttls">STARTTLS (port 587)</option>
          <option value="tls">TLS (port 465)</option>
          <option value="none">None (not recommended)</option>
        </select>
      </label>
      <label class="field"><span>User name</span><input bind:value={settings.email.username} autocomplete="off" /></label>
      <label class="field"><span>Password {settings.email.password_set ? "(saved — leave empty to keep)" : ""}</span><input type="password" bind:value={password} autocomplete="new-password" /></label>
      <label class="field"><span>From</span><input placeholder="me@example.com" bind:value={settings.email.from} /></label>
      <label class="field"><span>Send to (comma separated)</span><input placeholder="me@example.com" bind:value={settings.email.to} /></label>
      <div><button disabled={testing} onclick={testEmail}>{testing ? "Sending…" : "Send test email"}</button></div>
    </div>
  </div>

  <div class="row" style="margin-top: 14px">
    <button class="primary" disabled={saving} onclick={saveAll}>{saving ? "Saving…" : "Save"}</button>
  </div>
{/if}
