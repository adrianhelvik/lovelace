import { Show, createMemo, createSignal, type JSX } from "solid-js";
import type { Clip, Track } from "../types";
import TrackProperties from "./TrackProperties";
import UiIcon from "./UiIcon";
import AddIntentMenu from "./AddIntentMenu";

interface Props {
  tracks: Track[];
  selectedTrackIds: ReadonlySet<number>;
  selectedClipIds: ReadonlySet<number>;
  onAddInstrument: () => void;
  onAddSample: () => void;
  onAddDrums: () => void;
  onAddAudio: () => void;
  onOpenDsl: () => void;
  onBrowseSound: (trackId: number) => void;
  onOpenMotion: (trackId: number) => void;
  /** Mute (true) or unmute every selected track. */
  onSetTracksMuted: (muted: boolean) => void;
  /** Solo (true) or unsolo every selected track. */
  onSetTracksSoloed: (solo: boolean) => void;
  onDuplicateTracks: () => void;
  onGroupTracks: () => void;
  onDuplicateClips: () => void;
  onBeginTrackPropertyEdit: () => void;
  onChangeTrackVolume: (trackId: number, volume: number) => void;
  onChangeTrackPan: (trackId: number, pan: number) => void;
  onChangeTrackTranspose: (trackId: number, semitones: number) => void;
  onResetTrackProperties: (trackId: number) => void;
}

interface SelectedClip {
  clip: Clip;
  track: Track;
}

const buttonClass = "icon-button";
const toggleClass = "icon-button toggle";

export default function SelectionBar(props: Props): JSX.Element {
  const [propertiesOpen, setPropertiesOpen] = createSignal(false);
  const selectedTracks = createMemo(() =>
    props.tracks.filter((track) => props.selectedTrackIds.has(track.id)),
  );
  const selectedClips = createMemo<SelectedClip[]>(() =>
    props.tracks.flatMap((track) =>
      track.clips
        .filter((clip) => props.selectedClipIds.has(clip.id))
        .map((clip) => ({ clip, track })),
    ),
  );
  const clipParent = () => {
    const clips = selectedClips();
    const [first] = clips;
    if (!first) return null;
    const track = first.track;
    return clips.every((item) => item.track.id === track.id) ? track : null;
  };
  const clipTrackCount = () => new Set(selectedClips().map((item) => item.track.id)).size;
  const showClipContext = () => selectedClips().length > 0;
  // One rule for the label and the click: the button shows on when every
  // selected track is muted (soloed), and a click turns them all the other way.
  const allMuted = () => selectedTracks().every((track) => track.muted);
  const allSoloed = () => selectedTracks().every((track) => track.solo);
  const PropertiesButton = () => (
    <button
      class={toggleClass}
      onClick={() => setPropertiesOpen((open) => !open)}
      aria-expanded={propertiesOpen()}
      aria-controls="track-selection-properties"
      aria-label="Properties" title="Track properties"
    >
      <UiIcon name="settings" />
    </button>
  );

  return (
    <section
      class="shrink-0 border-b border-(--color-border) bg-(--color-bg)/70"
      aria-label="selection actions"
    >
      <div class="flex min-h-9 items-center gap-1 overflow-x-auto px-3 py-0.5 [&_button]:shrink-0">
        <Show
          when={showClipContext()}
          fallback={
            <>
              <div class="min-w-0 flex flex-1 items-center gap-2">
                <span class="text-[10px] uppercase tracking-wider text-(--color-accent-bright)">
                  <UiIcon name="sound" size={14} />
                </span>
                <span class="truncate text-xs font-semibold text-(--color-text)">
                  {`${selectedTracks().length} tracks`}
                </span>
              </div>
              <button
                class={`${toggleClass} w-auto px-2 text-xs`}
                aria-pressed={allMuted()}
                onClick={() => props.onSetTracksMuted(!allMuted())}
              >
                Mute
              </button>
              <button
                class={`${toggleClass} w-auto px-2 text-xs`}
                aria-pressed={allSoloed()}
                onClick={() => props.onSetTracksSoloed(!allSoloed())}
              >
                Solo
              </button>
              <button class={buttonClass} onClick={props.onGroupTracks} aria-label="Group" title="Group"><UiIcon name="folder" /></button>
              <PropertiesButton />
              <button
                class={buttonClass}
                onClick={props.onDuplicateTracks}
               aria-label="Duplicate" title="Duplicate"><UiIcon name="duplicate" /></button>
            </>
          }
        >
          <div class="min-w-0 flex flex-1 items-center gap-2">
            <span class="text-[10px] uppercase tracking-wider text-(--color-accent-bright)">
              <UiIcon name="notes" size={14} />
            </span>
            <span class="truncate text-xs font-semibold text-(--color-text)">
              {`${selectedClips().length} clips`}
            </span>
            <span class="truncate text-[10px] text-(--color-text-muted)">
              {clipParent()?.name ?? `${clipTrackCount()} tracks`}
            </span>
          </div>
          <button class={buttonClass} onClick={() => props.onDuplicateClips()} aria-label="Duplicate" title="Duplicate"><UiIcon name="duplicate" /></button>
          <Show when={clipParent()}>
            {(track) => (
              <>
              <button class={buttonClass} onClick={() => props.onOpenMotion(track().id)} aria-label="Motion" title="Motion"><UiIcon name="automation" /></button>
              <button
                class={buttonClass}
                onClick={() => props.onBrowseSound(track().id)}
               aria-label="Sound" title="Sound"><UiIcon name="sound" /></button>
              </>
            )}
          </Show>
        </Show>

        <span class="h-5 w-px shrink-0 bg-(--color-border)" />
        <button class={buttonClass} onClick={() => props.onAddInstrument()} aria-label="+ Instrument" title="+ Instrument"><UiIcon name="plus" /></button>
        <button class={buttonClass} onClick={() => props.onAddSample()} aria-label="+ Sample" title="+ Sample"><UiIcon name="audio" /></button>
        <AddIntentMenu
          onAddDrums={props.onAddDrums}
          onAddAudio={props.onAddAudio}
          onOpenDsl={props.onOpenDsl}
        />
      </div>
      <Show
        when={
          propertiesOpen() &&
          !showClipContext() &&
          selectedTracks().length > 0
        }
      >
        <TrackProperties
          tracks={selectedTracks()}
          onBeginEdit={props.onBeginTrackPropertyEdit}
          onChangeVolume={props.onChangeTrackVolume}
          onChangePan={props.onChangeTrackPan}
          onChangeTranspose={props.onChangeTrackTranspose}
          onReset={props.onResetTrackProperties}
        />
      </Show>
    </section>
  );
}
