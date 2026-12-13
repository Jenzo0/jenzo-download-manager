import { isValidElement, type ReactElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { UpdateInfo } from "../lib/api";

const openUrlMock = vi.fn(async (_url: string) => {});
const checkUpdateMock = vi.fn<() => Promise<UpdateInfo | null>>(async () => null);

vi.mock("../lib/links", async (importOriginal) => {
  const orig = await importOriginal<typeof import("../lib/links")>();
  return { ...orig, openUrl: openUrlMock };
});

vi.mock("../lib/api", async (importOriginal) => {
  const orig = await importOriginal<typeof import("../lib/api")>();
  return {
    ...orig,
    api: {
      ...orig.api,
      checkUpdate: checkUpdateMock,
    },
  };
});

const { checkForUpdates, releaseTagUrl, UpdateBannerContent, useUpdate } = await import("./UpdateBanner");

function findButtons(node: ReactNode, out: ReactElement<{ children?: ReactNode; onClick?: () => void }>[] = []) {
  if (Array.isArray(node)) {
    for (const child of node) findButtons(child, out);
    return out;
  }
  if (!isValidElement<{ children?: ReactNode; onClick?: () => void }>(node)) return out;
  if (node.type === "button") out.push(node);
  if (node.props.children !== undefined) findButtons(node.props.children, out);
  return out;
}

function textOf(node: ReactNode): string {
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) return node.map(textOf).join("");
  if (isValidElement<{ children?: ReactNode }>(node)) return textOf(node.props.children);
  return "";
}

describe("UpdateBanner fallback behavior", () => {
  afterEach(() => {
    openUrlMock.mockClear();
    checkUpdateMock.mockClear();
    useUpdate.setState({ info: null, later: null, phase: "idle", progress: 0 });
  });

  it("formats GitHub release tag URLs without duplicating the v prefix", () => {
    expect(releaseTagUrl("1.0.3")).toBe("https://github.com/Jenzo0/jenzo-download-manager/releases/tag/v1.0.3");
    expect(releaseTagUrl("v1.0.3")).toBe("https://github.com/Jenzo0/jenzo-download-manager/releases/tag/v1.0.3");
  });

  it("opens the GitHub release tag URL when canInstall is false", () => {
    const info: UpdateInfo = {
      version: "1.0.3",
      current: "1.0.2",
      notes: "Unsigned fallback release",
      canInstall: false,
    };
    const html = renderToStaticMarkup(<UpdateBannerContent info={info} phase="idle" progress={0} />);
    expect(html).toContain("JDM 1.0.3 is ready.");
    expect(html).toContain("You have 1.0.2.");
    expect(html).toContain("Get the update");
    expect(html).not.toContain("Restart &amp; update");

    const tree = UpdateBannerContent({ info, phase: "idle", progress: 0 });
    const buttons = findButtons(tree);
    const getUpdateBtn = buttons.find((b) => textOf(b) === "Get the update");
    const whatsNewBtn = buttons.find((b) => textOf(b) === "What’s new");
    expect(getUpdateBtn?.props.onClick).toBeDefined();
    expect(whatsNewBtn?.props.onClick).toBeDefined();

    getUpdateBtn!.props.onClick!();
    whatsNewBtn!.props.onClick!();
    expect(openUrlMock).toHaveBeenCalledTimes(2);
    expect(openUrlMock).toHaveBeenNthCalledWith(
      1,
      "https://github.com/Jenzo0/jenzo-download-manager/releases/tag/v1.0.3",
    );
    expect(openUrlMock).toHaveBeenNthCalledWith(
      2,
      "https://github.com/Jenzo0/jenzo-download-manager/releases/tag/v1.0.3",
    );
  });

  it("offers Restart & update when canInstall is true", () => {
    const onInstall = vi.fn();
    const info: UpdateInfo = {
      version: "1.0.3",
      current: "1.0.2",
      notes: null,
      canInstall: true,
    };
    const html = renderToStaticMarkup(<UpdateBannerContent info={info} phase="idle" progress={0} onInstall={onInstall} />);
    expect(html).toContain("Restart &amp; update");
    expect(html).not.toContain("Get the update");

    const tree = UpdateBannerContent({ info, phase: "idle", progress: 0, onInstall });
    const restartBtn = findButtons(tree).find((b) => textOf(b) === "Restart & update");
    expect(restartBtn?.props.onClick).toBeDefined();
    restartBtn!.props.onClick!();
    expect(onInstall).toHaveBeenCalledTimes(1);
    expect(openUrlMock).not.toHaveBeenCalled();
  });

  it("stores fallback UpdateInfo returned by checkUpdate()", async () => {
    const fallback: UpdateInfo = {
      version: "1.0.3",
      current: "1.0.2",
      notes: "Release notes",
      canInstall: false,
    };
    checkUpdateMock.mockResolvedValueOnce(fallback);

    await checkForUpdates();
    expect(useUpdate.getState().info).toEqual(fallback);
  });
});
