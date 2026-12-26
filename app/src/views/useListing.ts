import { useMemo } from "react";
import { useShallow } from "zustand/react/shallow";
import { t } from "../lib/i18n";
import { matchesFilter } from "../lib/present";
import { type AppState, useApp, visibleItems } from "../lib/store";
import { type AppMode, type StatusFilter, useUi } from "../lib/ui";

/** Ordered ids for the sidebar view + title-row status filter + search + mode. */
export function listIds(s: AppState, filter: StatusFilter, mode?: AppMode): string[] {
  const list = visibleItems(s, mode);
  return (filter === "all" ? list : list.filter((i) => matchesFilter(s.progress[i.id]?.status ?? i.status, filter))).map((i) => i.id);
}

/** Same as listIds, re-rendering only when the ordered list actually changes. */
export function useVisibleIds(): string[] {
  const filter = useUi((s) => s.filter);
  const appMode = useUi((s) => s.appMode);
  const select = useMemo(() => {
    let last: AppState | undefined;
    let ids: string[] = [];
    return (s: AppState) => {
      const live = filter !== "all" || ["speed", "eta", "progress"].includes(s.sort.key);
      if (last?.items !== s.items || last.view !== s.view || last.search !== s.search ||
          last.sort !== s.sort || (live && last.progress !== s.progress)) {
        ids = listIds(s, filter, appMode);
        last = s;
      }
      return ids;
    };
  }, [filter, appMode]);
  return useApp(useShallow(select));
}

/** Title for the current sidebar view. */
export function useViewTitle(): string {
  const appMode = useUi((s) => s.appMode);
  return useApp((s) => {
    const v = s.view;
    switch (v.kind) {
      case "all":
        return appMode === "jtm" ? t("All torrents") : t("All downloads");
      case "trash":
        return t("Trash");
      case "status":
        return { unfinished: t("Unfinished"), finished: t("Finished"), active: t("Active"), failed: t("Failed") }[v.id];
      case "category":
        return s.categories.find((c) => c.id === v.id)?.name ?? t("Category");
      case "queue":
        return s.queues.find((q) => q.id === v.id)?.name ?? t("Queue");
      case "grabber":
        return s.grabberProjects.find((g) => g.id === v.id)?.name ?? t("Grabber project");
    }
  });
}
