<script lang="ts">
  // Shown when per-app capture is not available.
  import { api } from "./api";
  import { live, toast, errorText } from "./stores.svelte";

  let busy = $state(false);

  async function install() {
    busy = true;
    try {
      const s = await api.installService();
      toast(s.running ? "Background service installed. Per-app tracking is on." : "Service installed; it is starting…");
    } catch (e) {
      toast(errorText(e), "error");
    } finally {
      busy = false;
    }
  }
</script>

{#if live.snap && live.snap.source !== "service"}
  <div class="banner">
    <div class="spacer">
      <strong>Per-app tracking is off</strong>
      <p class="small muted">
        The background service is not running, so speeds include home-network traffic and apps can't be told apart.
        Installing it needs administrator approval once.
      </p>
    </div>
    <button class="primary" disabled={busy} onclick={install}>{busy ? "Installing…" : "Install service"}</button>
  </div>
{:else if live.snap?.capture_error}
  <div class="banner bad">
    <div class="spacer">
      <strong>Capture problem</strong>
      <p class="small muted">{live.snap.capture_error}</p>
    </div>
  </div>
{/if}
