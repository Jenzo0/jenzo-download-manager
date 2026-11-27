import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { getLocale, setLanguage } from "./i18n";
import { applyAppearance } from "./store";
import type { Settings } from "./types";

declare const process: { getBuiltinModule(id: "node:fs"): { readFileSync(path: URL, encoding: "utf8"): string } };
const TOKENS_RAW = process.getBuiltinModule("node:fs").readFileSync(new URL("../design/tokens.css", import.meta.url), "utf8");

function makeFakeDom() {
  const attrs: Record<string, string> = {};
  const styleProps = new Map<string, string>();
  const classes = new Set<string>();
  const documentElement = {
    lang: "en",
    dir: "ltr",
    dataset: new Proxy<Record<string, string | undefined>>(attrs, {
      get: (t, p: string) => t[p],
      set: (t, p: string, v: string) => {
        t[p] = v;
        return true;
      },
    }),
    classList: {
      toggle: (name: string, force?: boolean) => {
        if (force === undefined) {
          if (classes.has(name)) classes.delete(name);
          else classes.add(name);
        } else if (force) classes.add(name);
        else classes.delete(name);
      },
      contains: (name: string) => classes.has(name),
    },
    style: {
      setProperty: (k: string, v: string) => styleProps.set(k, v),
      getPropertyValue: (k: string) => styleProps.get(k) ?? "",
      removeProperty: (k: string) => styleProps.delete(k),
    },
    removeAttribute: (name: string) => {
      if (name.startsWith("data-")) delete attrs[name.slice(5)];
    },
  };
  return { documentElement };
}

function baseSettings(theme: Settings["appearance"]["theme"]): Settings {
  return {
    general: {
      launchAtStartup: false,
      startMinimized: false,
      closeToTray: true,
      showCaptureDialog: true,
      showProgressWindow: false,
      showCompletionDialog: false,
      notifications: true,
      confirmDelete: true,
      useTrash: true,
      checkUpdates: false,
      language: "en",
      removeDeletedFiles: false,
      hideDockIcon: false,
    },
    appearance: {
      theme,
      accent: "jenzo",
      jtmAccent: "neon-emerald",
      density: "comfortable",
      motion: "system",
      reduceTransparency: false,
      windowTransparency: true,
      transparencyLevel: 75,
      neonGlow: true,
      windowMaterial: true,
      visibleColumns: ["name", "size", "status", "progress", "speed"],
      compactView: false,
    },
    downloads: {
      defaultDir: "C:\\Downloads",
      useCategoryFolders: true,
      defaultConnections: 8,
      maxConnections: 32,
      conflict: "ask",
      maxRetries: 10,
      speedLimit: 0,
      speedLimiterEnabled: false,
      verifyChecksums: true,
      autoStart: true,
    },
    connection: {
      userAgent: "",
      connectTimeoutSecs: 15,
      readTimeoutSecs: 30,
      httpVersion: "http1",
      maxConnectionsPerHost: 0,
      adaptiveConnections: true,
      bindInterface: "",
    },
    proxy: { mode: "none", address: "", username: "", password: "", bypass: [] },
    capture: {
      enabled: true,
      extensions: [],
      mimeTypes: [],
      excludedSites: [],
      minSizeKb: 0,
      bypassKey: "alt",
      videoButton: true,
      videoMinDurationSecs: 0,
    },
    sounds: { enabled: false, onComplete: false, onFailed: false, onQueueDone: false, volume: 0.5, completeSound: "classic" },
    clipboard: { monitor: false, ask: true },
    grabber: { defaultDepth: 1, maxPages: 10, concurrentRequests: 4, respectRobots: true },
    antivirus: { enabled: false, kind: "auto", command: "", args: "", extensions: [] },
    video: {
      ytdlpPath: "",
      ffmpegPath: "",
      autoUpdate: false,
      preferredHeight: 1080,
      container: "mp4",
      audioFormat: "mp3",
      embedSubtitles: false,
      subtitleLangs: "",
      embedThumbnail: false,
      embedMetadata: false,
      embedChapters: false,
      sponsorblock: "off",
      accelerate: true,
      cookiesFromBrowser: "",
      fileTemplate: "",
      numberPlaylistVideos: false,
    },
    huggingFace: { endpoint: "", token: "", folder: "" },
    shortcuts: {},
    onboardingDone: true,
    lastSeenVersion: "2.0.0",
  };
}

describe("v2.0 AMOLED theme, RTL Arabic, and contrast tokens", () => {
  const g = globalThis as unknown as { document?: unknown; window?: unknown };
  const origDoc = g.document;
  const origWin = g.window;

  beforeEach(() => {
    g.document = makeFakeDom();
    g.window = { matchMedia: () => ({ matches: true }) };
  });

  afterEach(() => {
    setLanguage("en");
    g.document = origDoc;
    g.window = origWin;
  });

  it("applies AMOLED theme and pure-black glass tint", () => {
    applyAppearance(baseSettings("amoled"));
    const root = (g.document as ReturnType<typeof makeFakeDom>).documentElement;
    expect(root.dataset.theme).toBe("amoled");
    expect(root.style.getPropertyValue("--glass-tint")).toContain("rgb(4 5 8");
  });

  it("defines true #000000 AMOLED canvas and AAA text tokens in tokens.css", () => {
    const idx = TOKENS_RAW.lastIndexOf('[data-theme="amoled"]');
    expect(idx).toBeGreaterThan(-1);
    const block = TOKENS_RAW.slice(idx, idx + 1200);
    expect(block).toContain("--bg-canvas: #000000;");
    expect(block).toContain("--surface-base: #000000;");
    expect(block).toContain("--text-primary: #f5f7fc;");
  });

  it("switches to RTL and Latin numerals for Arabic locale", () => {
    setLanguage("ar");
    const root = (g.document as ReturnType<typeof makeFakeDom>).documentElement;
    expect(root.dir).toBe("rtl");
    expect(root.lang).toBe("ar");
    expect(getLocale()).toBe("ar-u-nu-latn");
  });
});
