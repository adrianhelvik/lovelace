// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import BrowserSidebar from "./BrowserSidebar";
import { FILES_PER_PAGE } from "./BrowserFiles";
import { AUDIO_FILE_MIME, type FileBrowserApi, type FileFolder, type FolderListing } from "../fileBrowser";

beforeEach(() => {
  const stored = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => stored.get(key) ?? null,
    setItem: (key: string, value: string) => void stored.set(key, value),
    removeItem: (key: string) => void stored.delete(key),
  });
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const KICKS: FileFolder = { id: 1, name: "Kicks", path: "/Samples/Kicks", found: true };
const LOOPS: FileFolder = { id: 2, name: "Loops", path: "/Samples/Loops", found: true };

function file(root: string, relative: string) {
  return { name: relative.slice(relative.lastIndexOf("/") + 1), relative, path: `${root}/${relative}` };
}

/** A backend with two added folders. "Broken.wav" cannot be played. */
function fakeApi(extra: Partial<FileBrowserApi> = {}): FileBrowserApi {
  const listings: Record<string, FolderListing> = {
    "1:": { folders: [{ name: "Deep", relative: "Deep" }], files: [file("/Samples/Kicks", "Kick 1.wav"), file("/Samples/Kicks", "Broken.wav"), file("/Samples/Kicks", "Kick 2.wav")] },
    "1:Deep": { folders: [], files: [file("/Samples/Kicks", "Deep/Sub Kick.flac")] },
    "2:": { folders: [], files: [file("/Samples/Loops", "Kick Loop.aif")] },
  };
  let folders = [KICKS, LOOPS];
  return {
    folders: vi.fn(async () => folders),
    addFolder: vi.fn(async () => null),
    removeFolder: vi.fn(async (id: number) => (folders = folders.filter((folder) => folder.id !== id))),
    list: vi.fn(async (folder: number, relative: string) => listings[`${folder}:${relative}`] ?? { folders: [], files: [] }),
    search: vi.fn(async (query: string) => ({
      files: [{ ...file("/Samples/Kicks", "Deep/Sub Kick.flac"), folder: 1 }, { ...file("/Samples/Loops", "Kick Loop.aif"), folder: 2 }]
        .filter((found) => found.name.toLowerCase().includes(query.toLowerCase())),
      more: false,
    })),
    info: vi.fn(async (_folder: number, relative: string) => {
      if (relative.endsWith("Broken.wav")) throw new Error("cannot be played");
      return { seconds: relative.includes("2") ? 0.5 : 1.25, channels: 1, peaks: [0.2, 0.9, 0.4, 0.1] };
    }),
    ...extra,
  };
}

function renderFiles(api = fakeApi()) {
  const audition = vi.fn();
  const place = vi.fn();
  const stop = vi.fn();
  const view = render(() => <BrowserSidebar
    tracks={[]} targetTrackId={null} onChangeTarget={() => {}}
    onAuditionPreset={() => {}} onApplyPreset={() => {}}
    onAuditionEffects={() => {}} onApplyEffects={() => {}}
    onStopBrowserAudition={stop} userPresets={[]} onRemoveUserPreset={() => {}}
    userEffectChains={[]} onRemoveUserEffectChain={() => {}}
    favorites={new Set()} onToggleFavorite={() => {}}
    userPatterns={[]} onAuditionPattern={() => {}} onApplyPattern={() => {}}
    onRemoveUserPattern={() => {}} onOpenPatternManager={() => {}}
    onClose={() => {}} width={260} onResize={() => {}}
    files={api} onAuditionFile={audition} onPlaceFile={place}
  />);
  return { ...view, api, audition, place, stop };
}

async function openFilesTab() {
  await fireEvent.click(screen.getByRole("tab", { name: "Files" }));
  await screen.findByRole("button", { name: /^Kicks/ });
}

const fileRow = (name: string) => screen.findByRole("button", { name: new RegExp(`^${name}`) });

describe("the Files tab of the browser", () => {
  it("shows the added folders, their sub-folders and the audio files with their length", async () => {
    renderFiles();
    await openFilesTab();
    await fireEvent.click(screen.getByRole("button", { name: /^Kicks/ }));
    const kick = await fileRow("Kick 1.wav");
    await waitFor(() => expect(kick.textContent).toContain("1.25 s"));
    expect(kick.querySelector("svg path")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Sub Kick/ })).toBeNull();

    await fireEvent.click(screen.getByRole("button", { name: /^Deep/ }));
    expect(await fileRow("Sub Kick.flac")).toBeTruthy();
  });

  it("does not list a file it cannot play", async () => {
    renderFiles();
    await openFilesTab();
    await fireEvent.click(screen.getByRole("button", { name: /^Kicks/ }));
    await fileRow("Kick 2.wav");
    await waitFor(() => expect(screen.queryByRole("button", { name: /^Broken\.wav/ })).toBeNull());
  });

  it("plays a file on a click and stops it on a second click or Escape, without touching the song", async () => {
    const view = renderFiles();
    await openFilesTab();
    await fireEvent.click(screen.getByRole("button", { name: /^Kicks/ }));
    const kick = await fileRow("Kick 1.wav");
    await waitFor(() => expect(kick.textContent).toContain("1.25 s"));

    await fireEvent.click(kick);
    await waitFor(() => expect(view.audition).toHaveBeenCalledWith("/Samples/Kicks/Kick 1.wav", 1.25, 0));
    expect(kick.getAttribute("aria-pressed")).toBe("true");
    await fireEvent.click(kick);
    expect(view.stop).toHaveBeenCalledTimes(1);
    expect(kick.getAttribute("aria-pressed")).toBe("false");

    await fireEvent.click(kick);
    await waitFor(() => expect(view.audition).toHaveBeenCalledTimes(2));
    await fireEvent.keyDown(kick, { key: "Escape" });
    expect(view.stop).toHaveBeenCalledTimes(2);
    expect(view.place).not.toHaveBeenCalled();
  });

  it("plays the next file with the down arrow and adds the picked file with Enter", async () => {
    const view = renderFiles();
    await openFilesTab();
    await fireEvent.click(screen.getByRole("button", { name: /^Kicks/ }));
    const first = await fileRow("Kick 1.wav");
    await fireEvent.click(first);
    await waitFor(() => expect(view.audition).toHaveBeenCalledTimes(1));
    await fireEvent.keyDown(first, { key: "ArrowDown" });
    await waitFor(() => expect(view.audition).toHaveBeenLastCalledWith("/Samples/Kicks/Kick 2.wav", 0.5, 0));
    const second = await fileRow("Kick 2.wav");
    expect(document.activeElement).toBe(second);
    await fireEvent.keyDown(second, { key: "Enter" });
    expect(view.place).toHaveBeenCalledWith("/Samples/Kicks/Kick 2.wav");
  });

  it("finds files by name across every added folder", async () => {
    const view = renderFiles();
    await openFilesTab();
    await fireEvent.input(screen.getByRole("searchbox"), { target: { value: "kick" } });
    const found = await screen.findByRole("list", { name: "Files found" });
    await waitFor(() => expect(within(found).getAllByRole("button").map((row) => row.textContent)).toEqual([
      expect.stringContaining("Sub Kick.flac"), expect.stringContaining("Kick Loop.aif"),
    ]));
    expect(within(found).getByRole("button", { name: /^Sub Kick/ }).textContent).toContain("Kicks / Deep");
    expect(view.api.search).toHaveBeenLastCalledWith("kick");
  });

  it("drags a file as an audio file with its whole path", async () => {
    renderFiles();
    await openFilesTab();
    await fireEvent.click(screen.getByRole("button", { name: /^Kicks/ }));
    const kick = await fileRow("Kick 1.wav");
    const data = new Map<string, string>();
    const dataTransfer = { setData: (type: string, value: string) => data.set(type, value), effectAllowed: "" };
    await fireEvent.dragStart(kick, { dataTransfer });
    expect(data.get(AUDIO_FILE_MIME)).toBe("/Samples/Kicks/Kick 1.wav");
  });

  it("plays at the preview level and remembers it", async () => {
    const view = renderFiles();
    await openFilesTab();
    await fireEvent.input(screen.getByRole("slider", { name: "Preview level" }), { target: { value: "-12" } });
    await fireEvent.click(screen.getByRole("button", { name: /^Kicks/ }));
    await fireEvent.click(await fileRow("Kick 1.wav"));
    await waitFor(() => expect(view.audition).toHaveBeenCalledWith("/Samples/Kicks/Kick 1.wav", 1.25, -12));
    cleanup();
    renderFiles();
    await openFilesTab();
    expect((screen.getByRole("slider", { name: "Preview level" }) as HTMLInputElement).value).toBe("-12");
  });

  it("adds a folder through the folder dialog and removes one", async () => {
    const view = renderFiles(fakeApi({ addFolder: vi.fn(async () => ({ id: 3, name: "Snares", path: "/Samples/Snares", found: true })) }));
    await openFilesTab();
    await fireEvent.click(screen.getByRole("button", { name: "Add folder…" }));
    expect(await screen.findByRole("button", { name: /^Snares/ })).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Remove Loops from Files" }));
    await waitFor(() => expect(screen.queryByRole("button", { name: /^Loops/ })).toBeNull());
    expect(view.api.removeFolder).toHaveBeenCalledWith(2);
  });

  it("shows the first files of a large folder and more on request", async () => {
    const many = Array.from({ length: 10_000 }, (_, i) => file("/Samples/Kicks", `Hit ${i}.wav`));
    renderFiles(fakeApi({
      folders: vi.fn(async () => [KICKS]),
      list: vi.fn(async () => ({ folders: [], files: many })),
    }));
    await openFilesTab();
    await fileRow("Hit 0.wav");
    expect(document.querySelectorAll("button[data-kind=file]")).toHaveLength(FILES_PER_PAGE);
    await fireEvent.click(screen.getByRole("button", { name: `Show ${FILES_PER_PAGE} more of ${10_000 - FILES_PER_PAGE}` }));
    expect(document.querySelectorAll("button[data-kind=file]")).toHaveLength(2 * FILES_PER_PAGE);
  });
});
