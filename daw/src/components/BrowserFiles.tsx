import { For, Show, createEffect, createSignal, on, onCleanup, onMount, type JSX } from "solid-js";

import { AUDIO_FILE_MIME, formatFileLength, type AudioFile, type AudioFileInfo, type FileBrowserApi, type FileFolder, type FolderListing } from "../fileBrowser";
import { AUDIO_FORMATS } from "../audioFiles";
import { menuItem, openContextMenu } from "../contextMenu";
import { single } from "../lists";
import UiIcon from "./UiIcon";

/** An audio file in the tab, with the added folder it is in. */
export interface PickedFile extends AudioFile {
  folder: number;
}

interface Props {
  api: FileBrowserApi;
  /** The search box of the browser. Empty shows the folders. */
  query: string;
  /** The whole path of the file that was picked last, or null. */
  selectedPath: string | null;
  /** Play `file`. `info` is its length and picture when they are known. */
  onAudition: (file: PickedFile, info: AudioFileInfo | null) => void;
  /** Add the picked file to the song at the playhead. */
  onPlace: (file: PickedFile) => void;
  /** Preview level in dB. */
  level: number;
  onLevel: (db: number) => void;
}

/** How many files of one folder show at first, and how many more each
 *  "Show more" adds. A folder of ten thousand files stays quick to open. */
export const FILES_PER_PAGE = 200;

/** How many parts the small waveform of a file has. */
const PEAK_BUCKETS = 48;

const key = (folder: number, relative: string) => `${folder}:${relative}`;

/** The picture of a file: a bar per part, as loud as its loudest sample. */
function Waveform(props: { peaks: number[] }): JSX.Element {
  const path = () => props.peaks.map((peak, i) => {
    const h = Math.max(0.04, peak);
    return `M${i + 0.5} ${1 - h}V${1 + h}`;
  }).join("");
  return (
    <svg class="h-4 w-14 shrink-0 text-(--color-text-muted)" viewBox={`0 0 ${props.peaks.length} 2`} preserveAspectRatio="none" aria-hidden="true">
      <path d={path()} stroke="currentColor" stroke-width="0.7" vector-effect="non-scaling-stroke" fill="none" />
    </svg>
  );
}

/** The Files tab: folders of audio files the person added, a search over all
 *  of them, and a row per file with its length and a small waveform. A click
 *  plays a file. A drag places it. */
export default function BrowserFiles(props: Props): JSX.Element {
  const [folders, setFolders] = createSignal<FileFolder[] | null>(null);
  const [failure, setFailure] = createSignal<string | null>(null);
  const [open, setOpen] = createSignal<ReadonlySet<string>>(new Set());
  const [listings, setListings] = createSignal<ReadonlyMap<string, FolderListing | "loading" | "failed">>(new Map());
  const [shown, setShown] = createSignal<ReadonlyMap<string, number>>(new Map());
  const [infos, setInfos] = createSignal<ReadonlyMap<string, AudioFileInfo | "failed">>(new Map());
  const [results, setResults] = createSignal<{ query: string; files: PickedFile[]; more: boolean } | null>(null);
  let list: HTMLDivElement | undefined;

  onMount(() => {
    props.api.folders().then((loaded) => {
      setFolders(loaded);
      // A single folder opens by itself, so its files show at once.
      const only = single(loaded);
      if (only?.found) toggle(only.id, "");
    }, () => {
      setFolders([]);
      setFailure("The Files tab cannot read its folders.");
    });
  });

  async function addFolder() {
    try {
      const added = await props.api.addFolder();
      if (!added) return;
      setFolders((current) => [...(current ?? []).filter((folder) => folder.id !== added.id), added]);
      if (!open().has(key(added.id, ""))) toggle(added.id, "");
    } catch (error) {
      setFailure(`The folder could not be added. ${error instanceof Error ? error.message : String(error)}`);
    }
  }

  async function removeFolder(folder: FileFolder) {
    try {
      setFolders(await props.api.removeFolder(folder.id));
    } catch {
      setFailure(`"${folder.name}" could not be removed.`);
    }
  }

  function load(folder: number, relative: string) {
    const k = key(folder, relative);
    setListings((current) => new Map(current).set(k, "loading"));
    props.api.list(folder, relative).then(
      (listing) => setListings((current) => new Map(current).set(k, listing)),
      () => setListings((current) => new Map(current).set(k, "failed")),
    );
  }

  function toggle(folder: number, relative: string) {
    const k = key(folder, relative);
    const next = new Set(open());
    if (next.has(k)) next.delete(k);
    else {
      next.add(k);
      if (!listings().has(k) || listings().get(k) === "failed") load(folder, relative);
    }
    setOpen(next);
  }

  // The length and the waveform of a file are read when its row comes into
  // view, a few at a time, because reading them decodes the file.
  const waiting: { folder: number; relative: string }[] = [];
  let reading = 0;
  const requested = new Set<string>();
  function readNext() {
    while (reading < 3 && waiting.length > 0) {
      const { folder, relative } = waiting.shift()!;
      reading++;
      props.api.info(folder, relative, PEAK_BUCKETS).then(
        (info) => setInfos((current) => new Map(current).set(key(folder, relative), info)),
        () => setInfos((current) => new Map(current).set(key(folder, relative), "failed")),
      ).finally(() => { reading--; readNext(); });
    }
  }
  function want(folder: number, relative: string) {
    const k = key(folder, relative);
    if (requested.has(k)) return;
    requested.add(k);
    waiting.push({ folder, relative });
    readNext();
  }
  const observer = typeof IntersectionObserver === "undefined" ? null : new IntersectionObserver((entries) => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      const row = entry.target as HTMLElement;
      want(Number(row.dataset.folder), row.dataset.relative!);
      observer?.unobserve(row);
    }
  }, { rootMargin: "200px 0px" });
  onCleanup(() => observer?.disconnect());
  function watch(row: HTMLElement, file: PickedFile) {
    if (observer) observer.observe(row);
    else want(file.folder, file.relative);
  }

  let searchTimer: ReturnType<typeof setTimeout> | undefined;
  let searchRequest = 0;
  createEffect(on(() => props.query.trim(), (query) => {
    clearTimeout(searchTimer);
    const request = ++searchRequest;
    if (query === "") { setResults(null); return; }
    searchTimer = setTimeout(() => {
      props.api.search(query).then((found) => {
        if (request === searchRequest) setResults({ query, files: found.files, more: found.more });
      }, () => {
        if (request === searchRequest) setResults({ query, files: [], more: false });
      });
    }, 150);
  }));
  onCleanup(() => clearTimeout(searchTimer));

  const fileRows = () => list ? Array.from(list.querySelectorAll<HTMLButtonElement>("button[data-file-row]")) : [];

  function moveFocus(from: HTMLElement, delta: 1 | -1) {
    const rows = fileRows();
    const next = rows[rows.indexOf(from as HTMLButtonElement) + delta];
    if (!next) return;
    next.focus();
    next.scrollIntoView?.({ block: "nearest" });
    if (next.dataset.kind === "file") next.click();
  }

  function onRowKeyDown(event: KeyboardEvent, row: { kind: "folder"; folder: number; relative: string; open: boolean } | { kind: "file"; file: PickedFile }) {
    const target = event.currentTarget as HTMLElement;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      moveFocus(target, event.key === "ArrowDown" ? 1 : -1);
    } else if (row.kind === "folder" && (event.key === "ArrowRight" ? !row.open : event.key === "ArrowLeft" ? row.open : false)) {
      event.preventDefault();
      toggle(row.folder, row.relative);
    } else if (event.key === "Enter") {
      event.preventDefault();
      if (row.kind === "folder") toggle(row.folder, row.relative);
      else if (props.selectedPath === row.file.path) props.onPlace(row.file);
      else props.onAudition(row.file, info(row.file));
    }
  }

  const info = (file: PickedFile) => {
    const known = infos().get(key(file.folder, file.relative));
    return known && known !== "failed" ? known : null;
  };

  function FileRow(rowProps: { file: PickedFile; depth: number; where?: string }): JSX.Element {
    const known = () => infos().get(key(rowProps.file.folder, rowProps.file.relative));
    const picked = () => props.selectedPath === rowProps.file.path;
    return (
      <Show when={known() !== "failed"}>
        <li>
          <button ref={(row) => watch(row, rowProps.file)}
            class="toggle group/file flex h-8 w-full cursor-grab items-center gap-2 pr-2 text-left active:cursor-grabbing"
            style={{ "padding-left": `${12 + rowProps.depth * 14}px` }}
            data-file-row data-kind="file" data-browser-audition
            data-folder={rowProps.file.folder} data-relative={rowProps.file.relative}
            aria-pressed={picked()} title={rowProps.file.path}
            draggable={true}
            onDragStart={(event) => {
              if (!event.dataTransfer) return;
              event.dataTransfer.setData(AUDIO_FILE_MIME, rowProps.file.path);
              event.dataTransfer.setData("text/plain", rowProps.file.name);
              event.dataTransfer.effectAllowed = "copy";
            }}
            onClick={() => props.onAudition(rowProps.file, info(rowProps.file))}
            onDblClick={() => props.onPlace(rowProps.file)}
            onKeyDown={(event) => onRowKeyDown(event, { kind: "file", file: rowProps.file })}>
            <span class="min-w-0 flex-1">
              <span class="block truncate text-xs leading-tight">{rowProps.file.name}</span>
              <Show when={rowProps.where}>
                <span class="block truncate text-[10px] leading-tight text-(--color-text-muted)">{rowProps.where}</span>
              </Show>
            </span>
            <Show when={info(rowProps.file)} fallback={<span class="h-4 w-14 shrink-0" />}>
              {(loaded) => <Waveform peaks={loaded().peaks} />}
            </Show>
            <span class="tabular w-10 shrink-0 text-right text-[10px] text-(--color-text-muted)">
              {info(rowProps.file) ? formatFileLength(info(rowProps.file)!.seconds) : ""}
            </span>
          </button>
        </li>
      </Show>
    );
  }

  function FolderBody(bodyProps: { folder: number; relative: string; depth: number }): JSX.Element {
    const k = () => key(bodyProps.folder, bodyProps.relative);
    const listing = () => listings().get(k());
    const limit = () => shown().get(k()) ?? FILES_PER_PAGE;
    return (
      <Show when={listing()} keyed>
        {(current) => current === "loading"
          ? <p class="py-1 text-[11px] text-(--color-text-muted)" style={{ "padding-left": `${12 + bodyProps.depth * 14}px` }}>Reading the folder…</p>
          : current === "failed"
          ? <p class="py-1 text-[11px] text-(--color-danger)" style={{ "padding-left": `${12 + bodyProps.depth * 14}px` }}>This folder cannot be read.</p>
          : (
            <ul>
              <For each={current.folders}>
                {(sub) => <FolderRow folder={bodyProps.folder} relative={sub.relative} name={sub.name} depth={bodyProps.depth} />}
              </For>
              <For each={current.files.slice(0, limit())}>
                {(file) => <FileRow file={{ ...file, folder: bodyProps.folder }} depth={bodyProps.depth} />}
              </For>
              <Show when={current.files.length > limit()}>
                <li>
                  <button class="h-7 w-full text-left text-[11px] text-(--color-accent-bright) hover:underline" style={{ "padding-left": `${12 + bodyProps.depth * 14}px` }}
                    onClick={() => setShown((current) => new Map(current).set(k(), limit() + FILES_PER_PAGE))}>
                    Show {Math.min(FILES_PER_PAGE, current.files.length - limit())} more of {current.files.length - limit()}
                  </button>
                </li>
              </Show>
              <Show when={current.folders.length === 0 && current.files.length === 0}>
                <li class="py-1 text-[11px] text-(--color-text-muted)" style={{ "padding-left": `${12 + bodyProps.depth * 14}px` }}>No audio files here.</li>
              </Show>
            </ul>
          )}
      </Show>
    );
  }

  function FolderRow(rowProps: { folder: number; relative: string; name: string; depth: number }): JSX.Element {
    const isOpen = () => open().has(key(rowProps.folder, rowProps.relative));
    return (
      <li>
        <button class="flex h-7 w-full items-center gap-1.5 pr-2 text-left text-xs text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
          style={{ "padding-left": `${12 + rowProps.depth * 14}px` }}
          data-file-row data-kind="folder" aria-expanded={isOpen()}
          onClick={() => toggle(rowProps.folder, rowProps.relative)}
          onKeyDown={(event) => onRowKeyDown(event, { kind: "folder", folder: rowProps.folder, relative: rowProps.relative, open: isOpen() })}>
          <UiIcon name="chevronRight" size={11} class={isOpen() ? "rotate-90" : ""} />
          <UiIcon name="folder" size={13} />
          <span class="truncate">{rowProps.name}</span>
        </button>
        <Show when={isOpen()}>
          <FolderBody folder={rowProps.folder} relative={rowProps.relative} depth={rowProps.depth + 1} />
        </Show>
      </li>
    );
  }

  /** Where a found file is: its added folder and the folders inside it. */
  function whereIs(file: PickedFile): string {
    const folder = folders()?.find((item) => item.id === file.folder)?.name ?? "";
    const inside = file.relative.includes("/") ? file.relative.slice(0, file.relative.lastIndexOf("/")) : "";
    return inside ? `${folder} / ${inside.split("/").join(" / ")}` : folder;
  }

  return (
    <div ref={list} class="flex flex-col">
      <div class="flex items-center gap-2 border-b border-(--color-border)/50 px-3 py-1.5">
        <button class="chip-button hover:chip-button-hover shrink-0 text-[11px]" onClick={() => void addFolder()}
          title="Add a folder of audio files to the browser">
          Add folder…
        </button>
        <label class="flex min-w-0 flex-1 items-center gap-1.5 text-[10px] text-(--color-text-muted)" title="How loud a file plays when you click it. The song does not change.">
          <UiIcon name="volume" size={13} />
          <input type="range" class="h-1 min-w-0 flex-1 accent-(--color-accent)" min="-30" max="6" step="1"
            aria-label="Preview level" value={props.level} onInput={(event) => props.onLevel(Number(event.currentTarget.value))} />
          <span class="tabular w-10 shrink-0 text-right">{props.level > 0 ? "+" : ""}{props.level} dB</span>
        </label>
      </div>
      <Show when={failure()}>
        <p class="px-3 py-1.5 text-[11px] text-(--color-danger)" role="alert">{failure()}</p>
      </Show>
      <Show when={props.query.trim() === ""} fallback={
        <Show when={results()} fallback={<p class="px-4 py-3 text-xs text-(--color-text-muted)">Searching…</p>}>
          {(found) => (
            <>
              <ul class="py-0.5" aria-label="Files found">
                <For each={found().files}>{(file) => <FileRow file={file} depth={0} where={whereIs(file)} />}</For>
              </ul>
              <Show when={found().files.length === 0}>
                <p class="px-4 py-3 text-xs text-(--color-text-muted)">No files match “{found().query}”.</p>
              </Show>
              <Show when={found().more}>
                <p class="px-4 py-2 text-[11px] text-(--color-text-muted)">More files match. Add a word to find fewer.</p>
              </Show>
            </>
          )}
        </Show>
      }>
        <Show when={folders()} fallback={<p class="px-4 py-3 text-xs text-(--color-text-muted)">Reading your folders…</p>}>
          {(added) => (
            <>
              <ul class="py-0.5" aria-label="Folders">
                <For each={added()}>
                  {(folder) => {
                    const isOpen = () => open().has(key(folder.id, ""));
                    return (
                      <li class="group/folder relative"
                        onContextMenu={(event) => openContextMenu(event, [menuItem("Remove from Files", () => void removeFolder(folder))])}>
                        <button class="flex h-8 w-full items-center gap-1.5 px-3 pr-8 text-left text-xs font-semibold text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text) disabled:opacity-60"
                          data-file-row data-kind="folder" aria-expanded={folder.found ? isOpen() : undefined} title={folder.path}
                          disabled={!folder.found}
                          onClick={() => toggle(folder.id, "")}
                          onKeyDown={(event) => onRowKeyDown(event, { kind: "folder", folder: folder.id, relative: "", open: isOpen() })}>
                          <UiIcon name="chevronRight" size={11} class={isOpen() ? "rotate-90" : ""} />
                          <UiIcon name="folder" size={14} />
                          <span class="truncate">{folder.name}</span>
                          <Show when={!folder.found}><span class="shrink-0 font-normal text-(--color-danger)">Missing folder</span></Show>
                        </button>
                        <button class="absolute right-2 top-2 grid h-4 w-4 place-items-center rounded text-(--color-text-muted) opacity-0 hover:text-(--color-text) focus-visible:opacity-100 group-hover/folder:opacity-100"
                          aria-label={`Remove ${folder.name} from Files`} title="Remove from Files. The folder stays on disk."
                          onClick={() => void removeFolder(folder)}>
                          <UiIcon name="close" size={11} />
                        </button>
                        <Show when={folder.found && isOpen()}>
                          <FolderBody folder={folder.id} relative="" depth={1} />
                        </Show>
                      </li>
                    );
                  }}
                </For>
              </ul>
              <Show when={added().length === 0}>
                <div class="px-4 py-3 text-xs leading-relaxed text-(--color-text-muted)">
                  <p>Add a folder of samples to see its audio files here.</p>
                  <p class="mt-1">Click a file to hear it. Drag it to a track or a drum pad. {AUDIO_FORMATS}.</p>
                </div>
              </Show>
            </>
          )}
        </Show>
      </Show>
    </div>
  );
}
