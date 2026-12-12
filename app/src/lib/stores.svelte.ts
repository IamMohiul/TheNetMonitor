// App-wide reactive state: the live snapshot and the UI settings.
import { listen } from "@tauri-apps/api/event";
import { api, type LiveSnapshot, type SeriesPoint, type UiSettings } from "./api";

const SERIES_MAX = 900;

export const live = $state<{ snap: LiveSnapshot | null; series: SeriesPoint[] }>({ snap: null, series: [] });
export const ui = $state<{ s: UiSettings | null }>({ s: null });

let started = false;

export async function startLive() {
  if (started) return;
  started = true;
  live.snap = await api.live();
  live.series = await api.series(SERIES_MAX);
  ui.s = await api.uiSettings();
  await listen<LiveSnapshot>("live", (e) => {
    live.snap = e.payload;
    const p = e.payload;
    const next = live.series.length >= SERIES_MAX ? live.series.slice(1) : live.series.slice();
    next.push({ ts: p.ts, internet: p.internet, lan: p.lan });
    live.series = next;
  });
  await listen("ui-settings", async () => { ui.s = await api.uiSettings(); });
}

export async function saveUi(patch: Partial<UiSettings>) {
  if (!ui.s) return;
  const next = { ...ui.s, ...patch };
  ui.s = next;
  await api.setUiSettings(next);
}

// Small toast messages
export const toasts = $state<{ list: { id: number; text: string; kind: "ok" | "error"; action?: { label: string; run: () => void } }[] }>({ list: [] });
let toastId = 0;
export function toast(text: string, kind: "ok" | "error" = "ok", action?: { label: string; run: () => void }) {
  const id = ++toastId;
  toasts.list = [...toasts.list, { id, text, kind, action }];
  setTimeout(() => { toasts.list = toasts.list.filter((t) => t.id !== id); }, kind === "error" ? 8000 : 5000);
}
export function errorText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e);
}
