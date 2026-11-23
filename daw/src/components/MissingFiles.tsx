import { For, type JSX } from "solid-js";

import UiIcon from "./UiIcon";

interface Props {
  /** The whole paths of the files that are gone. */
  files: string[];
  /** Ask the person where the file at `path` went. */
  onLocate: (path: string) => void;
  onClose: () => void;
}

const fileName = (path: string) => path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1) || path;
const folderOf = (path: string) => path.slice(0, Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"))) || path;

/** The audio files of the project that are gone from their place on disk.
 *  Each has a button to point at its new place. */
export default function MissingFiles(props: Props): JSX.Element {
  return (
    <section aria-label="Missing files" class="flex flex-col gap-1 border-b border-(--color-danger-border) bg-(--color-danger-tint) px-5 py-2 text-xs shadow-lg backdrop-blur">
      <div class="flex items-center gap-3">
        <span class="min-w-0 flex-1 font-medium text-(--color-danger)">
          {props.files.length === 1 ? "Missing file. Its track plays without it." : `${props.files.length} missing files. Their tracks play without them.`}
        </span>
        <button class="grid h-6 w-6 shrink-0 place-items-center rounded text-(--color-danger) hover:bg-(--color-danger)/15" aria-label="Close the list of missing files" title="Close"
          onClick={() => props.onClose()}><UiIcon name="close" size={12} /></button>
      </div>
      <ul class="flex max-h-40 flex-col gap-1 overflow-y-auto">
        <For each={props.files}>
          {(path) => (
            <li class="flex min-w-0 items-center gap-2">
              <span class="min-w-0 flex-1 truncate text-(--color-text)" title={path}>
                {fileName(path)} <span class="text-(--color-text-muted)">was in {folderOf(path)}</span>
              </span>
              <button class="chip-button hover:chip-button-hover shrink-0 text-[11px]" aria-label={`Locate ${fileName(path)}`}
                title="Point at the file's new place. Files that were beside it are found too."
                onClick={() => props.onLocate(path)}>
                Locate…
              </button>
            </li>
          )}
        </For>
      </ul>
    </section>
  );
}
