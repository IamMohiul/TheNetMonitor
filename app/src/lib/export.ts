// Save a period as an Excel or PDF report (asks where to save).
import { save } from "@tauri-apps/plugin-dialog";
import { api } from "./api";
import { toast, errorText } from "./stores.svelte";
import { addDays, dateInput, localIso } from "./format";

export async function exportPeriod(from: Date, to: Date, title: string, format: "xlsx" | "pdf"): Promise<void> {
  const first = dateInput(from);
  const last = dateInput(addDays(to, -1));
  const name = first === last ? `TheNetMonitor ${first}.${format}` : `TheNetMonitor ${first} to ${last}.${format}`;
  const path = await save({
    defaultPath: name,
    filters: format === "xlsx" ? [{ name: "Excel workbook", extensions: ["xlsx"] }] : [{ name: "PDF document", extensions: ["pdf"] }],
  });
  if (!path) return;
  try {
    const written = await api.exportReport(localIso(from), localIso(to), title, path);
    toast("Report saved.", "ok", { label: "Show in folder", run: () => api.reveal(written) });
  } catch (e) {
    toast(errorText(e), "error");
  }
}
