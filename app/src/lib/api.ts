// Types and calls shared with the Rust side (field names match serde).
import { invoke } from "@tauri-apps/api/core";

export interface Rate { down: number; up: number }
export interface AppRate { name: string; path: string; internet: Rate; lan: Rate }
export type AdapterKind = "wifi" | "ethernet" | "mobile" | "vpn" | "other";
export interface AdapterRate {
  id: string; name: string; description: string; kind: AdapterKind; rate: Rate;
  link_speed: number; total_down: number; total_up: number;
}
export type PlanState = "ok" | "on_track" | "warning" | "reached";
export interface PlanStatus {
  enabled: boolean; down: number; up: number; used: number; limit: number; projected: number;
  period_label: string; period_start: number; period_end: number; state: PlanState;
  alerts: string[]; network_blocked: boolean;
}
export interface LiveSnapshot {
  ts: number; source: "service" | "adapters"; internet: Rate; lan: Rate; apps: AppRate[];
  adapters: AdapterRate[]; plan: PlanStatus; capture_error: string | null; service_version: string | null;
}
export interface SeriesPoint { ts: number; internet: Rate; lan: Rate }
export interface UsageRow {
  name: string; path: string; internet_down: number; internet_up: number; lan_down: number; lan_up: number;
}
export type Bucket = "minute" | "hour" | "day" | "month";
export interface TimelinePoint { start: number; internet_down: number; internet_up: number; lan_down: number; lan_up: number }

export interface PlanSettings {
  enabled: boolean; limit_bytes: number; reset_day: number; count_upload: boolean; warn_percent: number;
  warn_on_track: boolean; email_alerts: boolean; cut_off: boolean; shutdown: boolean;
}
export interface EmailSettings {
  smtp_host: string; smtp_port: number; security: "starttls" | "tls" | "none"; username: string;
  password_set: boolean; from: string; to: string;
}
export interface ReportSchedule {
  enabled: boolean; frequency: "daily" | "weekly" | "monthly"; format: "xlsx" | "pdf" | "both"; folder: string; email: boolean;
}
export interface ServiceSettings { plan: PlanSettings; email: EmailSettings; reports: ReportSchedule }

export type GraphStyle = "text" | "area" | "bars";
export interface UiSettings {
  widget_enabled: boolean; click_through: boolean; opacity: number; widget_graph: GraphStyle; widget_split: boolean;
  font_size: number; custom_position: [number, number] | null; hide_on_fullscreen: boolean; bits: boolean;
  chart_style: GraphStyle; chart_split: boolean; down_color: string; up_color: string; theme: string;
  autostart: boolean; notified: string[];
}
export interface ServiceInfo { installed: boolean; running: boolean; exe_found: boolean }

export const api = {
  live: () => invoke<LiveSnapshot>("get_live"),
  series: (seconds: number) => invoke<SeriesPoint[]>("get_series", { seconds }),
  usage: (from: string, to: string) => invoke<UsageRow[]>("get_usage", { from, to }),
  timeline: (from: string, to: string, bucket: Bucket) => invoke<TimelinePoint[]>("get_timeline", { from, to, bucket }),
  serviceSettings: () => invoke<ServiceSettings>("get_service_settings"),
  setServiceSettings: (settings: ServiceSettings, newPassword: string | null) =>
    invoke<ServiceSettings>("set_service_settings", { settings, newPassword }),
  restoreNetwork: () => invoke<boolean>("restore_network"),
  testEmail: () => invoke<boolean>("test_email"),
  runReportNow: () => invoke<string[]>("run_report_now"),
  exportReport: (from: string, to: string, title: string, path: string) =>
    invoke<string>("export_report", { from, to, title, path }),
  uiSettings: () => invoke<UiSettings>("get_ui_settings"),
  setUiSettings: (settings: UiSettings) => invoke<UiSettings>("set_ui_settings", { settings }),
  serviceStatus: () => invoke<ServiceInfo>("service_status"),
  installService: () => invoke<ServiceInfo>("install_service"),
  reveal: (path: string) => invoke<void>("reveal_file", { path }),
};
