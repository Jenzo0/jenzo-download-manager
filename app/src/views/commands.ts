import { openMenuAt } from "../components/MenuHost";
import { actions, patchSettings } from "../lib/actions";
import { api } from "../lib/api";
import { formatBytes } from "../lib/format";
import { needsRepair } from "../lib/integration";
import { useApp } from "../lib/store";
import { type MenuEntry, attempt, toast, useUi } from "../lib/ui";

async function browserCheck() {
  const status = await attempt(api.integrationStatus(), "Browser check failed");
  if (!status) return;
  if (!needsRepair(status)) return toast("Browser integration connected");
  useUi.getState().openSheet({ kind: "settings", section: "browser" });
  toast(status.extensionOutdated ? "Reload the updated extension" : "Check the native host, then reconnect the extension", {
    action: { label: "Repair", run: () => void attempt(api.repairIntegration(), "Repair failed").then((s) => {
      if (s) toast(needsRepair(s) ? "Reload your extension and check the browser status again" : "Browser integration connected");
    }) },
  });
}

async function library(anchor: HTMLElement) {
  toast("Checking local files", { body: "Reading completed files to compare SHA-256 hashes." });
  const rows = await attempt(api.checkLibrary(), "Library check failed");
  if (!rows) return;
  const issues = rows.filter((r) => r.duplicateOf || r.checkpointValid === false || (r.issue && r.issue !== "directory"));
  if (!issues.length) return toast("No missing files, duplicates or invalid checkpoints found");
  const page = (offset: number) => {
    const entries: MenuEntry[] = issues.slice(offset, offset + 10).map((r) => ({
      label: (r.duplicateOf ? "Duplicate" : r.issue || "Invalid checkpoint") + " · " + r.fileName,
      onSelect: () => actions.details(r.id),
    }));
    if (offset + 10 < issues.length) entries.push({ label: "Next", onSelect: () => page(offset + 10) });
    openMenuAt(anchor, entries);
  };
  page(0);
}

export async function commandMenu(anchor: HTMLElement, query: string) {
  const st = useApp.getState();
  const ui = useUi.getState();
  const settings = st.settings;
  if (!settings) return;
  const { SECTIONS } = await import("./sheets/SettingsSheet");
  const q = query.trim().toLowerCase();
  const iface = settings.connection.bindInterface;
  const rows: [string, () => unknown][] = [
    ["Add URL", actions.openAddUrl], ["Add torrent", actions.openTorrentFile],
    ["Check download library", () => library(anchor)], ["Browser integration check", browserCheck],
    ["Recovery · failed downloads", () => st.setView({ kind: "status", id: "failed" })],
    ["Monthly usage", async () => {
      const months = await attempt(api.monthlyUsage(), "Usage unavailable");
      if (months) toast("Monthly payload", { body: Object.entries(months).reverse().map(([m, n]) => m + " " + formatBytes(n)).join(" · ") || "No transfers recorded" });
    }],
    ["Low resource mode · " + (settings.lowResource ? "disable" : "enable"), () => patchSettings({ lowResource: !settings.lowResource })],
    ["Smart priority · " + (settings.smartPriority ? "disable" : "enable"), () => patchSettings({ smartPriority: !settings.smartPriority })],
    ["Scheduler", () => ui.openSheet({kind: "scheduler"})], ["Analytics", () => ui.openSheet({kind: "analytics"})],
    ["Toggle speed limiter", actions.toggleLimiter], ["Pause all", actions.pauseAll],
    ["AI models", () => attempt(api.openWindow("model", ""), "Cannot open models")],
  ];
  const quota = /^quota (\d{1,6})$/.exec(q);
  if (quota) rows.unshift(["Set monthly alert · " + quota[1] + " GiB", () => patchSettings({ monthlyAlertBytes: Number(quota[1]) * 1024 ** 3 })]);
  const profile = /^profile (\d{1,8})$/.exec(q);
  if (profile && iface) rows.unshift(["Limit " + iface + " · " + profile[1] + " KiB/s", () => patchSettings({ networkLimits: { [iface]: Number(profile[1]) * 1024 } })]);
  for (const section of SECTIONS) rows.push(["Settings · " + section.label, () => ui.openSheet({ kind: "settings", section: section.id })]);
  for (const i of Object.values(st.items)) {
    if (!i.trashed && i.fileName.toLowerCase().includes(q)) rows.push(["Details · " + i.fileName, () => actions.details(i.id)]);
    if (rows.length > 65) break;
  }
  const matches = rows.filter(([name], index) => (index === 0 && (quota || (profile && iface))) || name.toLowerCase().includes(q));
  const entries = matches.slice(0, 12).map(([label, run]) => ({ label, onSelect: () => { void run(); } }));
  if (entries.length) openMenuAt(anchor, entries);
  else toast("No matching command");
}
