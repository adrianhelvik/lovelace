import { Show, createMemo, createSignal, type JSX } from "solid-js";
import type { Clip, Track } from "../types";
import TrackProperties from "./TrackProperties";
import UiIcon from "./UiIcon";
import AddIntentMenu from "./AddIntentMenu";

interface Props {
  tracks: Track[];
  selectedTrackIds: ReadonlySet<number>;
  selectedClipIds: ReadonlySet<number>;
  armedTrackId: number | null;
  onAddInstrument: () => void;
  onAddSample: () => void;
  onAddDrums: () => void;
  onAddAudio: () => void;
  onOpenDsl: () => void;
  onBrowseSound: (trackId: number) => void;
  onOpenEffects: (trackId: number) => void;
  onOpenMotion: (trackId: number) => void;
  onToggleRecordArm: (trackId: number) => void;
  onToggleTrackMute: (trackId: number) => void;
  onToggleTrackSolo: (trackId: number) => void;
  onDuplicateTracks: () => void;
  onGroupTracks: () => void;
  onOpenClip: (clipId: number) => void;
  onToggleClipMute: (clipId: number) => void;
  onToggleClipLoop: (clipId: number) => void;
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
  const oneTrack = () => selectedTracks().length === 1 ? selectedTracks()[0]! : null;
  const oneClip = () => selectedClips().length === 1 ? selectedClips()[0]! : null;
  const clipParent = () => {
    const clips = selectedClips();
    if (clips.length === 0) return null;
    const track = clips[0]!.track;
    return clips.every((item) => item.track.id === track.id) ? track : null;
  };
  const showClipContext = () => selectedClips().length > 0;
  const PropertiesButton = () => (
    <button
      class={buttonClass}
      classList={{
        "border-(--color-accent) text-(--color-accent-bright)": propertiesOpen(),
      }}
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
            <Show
              when={selectedTracks().length > 0}
              fallback={
                <div class="min-w-0 flex-1 text-[11px] text-(--color-text-muted)">

                </div>
              }
            >
              <div class="min-w-0 flex flex-1 items-center gap-2">
                <span class="text-[10px] uppercase tracking-wider text-(--color-accent-bright)">
                  <UiIcon name="sound" size={14} />
                </span>
                <span class="truncate text-xs font-semibold text-(--color-text)">
                  {oneTrack()?.name ?? `${selectedTracks().length} tracks`}
                </span>
              </div>

              <Show
                when={oneTrack()}
                fallback={
                  <>
                    <button
                      class={buttonClass}
                      onClick={() =>
                        props.onToggleTrackMute(selectedTracks()[0]!.id)
                      }
                    >
                      {selectedTracks().every((track) => track.muted)
                        ? "Unmute"
                        : "Mute"}
                    </button>
                    <button
                      class={buttonClass}
                      onClick={() =>
                        props.onToggleTrackSolo(selectedTracks()[0]!.id)
                      }
                    >
                      {selectedTracks().every((track) => track.solo)
                        ? "Unsolo"
                        : "Solo"}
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
                {(track) => (
                  <>
                    <button
                      class={buttonClass}
                      onClick={() => props.onBrowseSound(track().id)}
                     aria-label="Sound" title="Sound"><UiIcon name="sound" /></button>
                    <button class={buttonClass} onClick={() => props.onOpenMotion(track().id)} aria-label="Motion" title="Motion"><UiIcon name="wave" /></button>
                    <button
                      class={buttonClass}
                      aria-label="FX" title="Effects" onClick={() => props.onOpenEffects(track().id)}
                    >
                      <UiIcon name="effects" />
                    </button>
                    <button
                      class={buttonClass}
                      classList={{
                        "border-(--color-record) text-(--color-record)":
                          props.armedTrackId === track().id,
                      }}
                      onClick={() => props.onToggleRecordArm(track().id)}
                      aria-label="Arm" title="Arm recording" aria-pressed={props.armedTrackId === track().id}
                    >
                      <UiIcon name="record" />
                    </button>
                    <PropertiesButton />
                    <button
                      class={buttonClass}
                      onClick={props.onDuplicateTracks}
                     aria-label="Duplicate" title="Duplicate"><UiIcon name="duplicate" /></button>
                  </>
                )}
              </Show>
            </Show>
          }
        >
          <div class="min-w-0 flex flex-1 items-center gap-2">
            <span class="text-[10px] uppercase tracking-wider text-(--color-accent-bright)">
              <UiIcon name="notes" size={14} />
            </span>
            <span class="truncate text-xs font-semibold text-(--color-text)">
              {oneClip()
                ? oneClip()!.clip.name || `clip ${oneClip()!.clip.id}`
                : `${selectedClips().length} clips`}
            </span>
            <span class="truncate text-[10px] text-(--color-text-muted)">
              {clipParent()?.name ?? `${selectedTracks().length} tracks`}
            </span>
          </div>
          <Show when={oneClip()}>
            {(item) => (
              <>
                <button
                  class={buttonClass}
                  onClick={() => props.onOpenClip(item().clip.id)}
                 aria-label="Edit notes" title="Edit notes"><UiIcon name="notes" /></button>
                <button
                  class={buttonClass}
                  classList={{
                    "border-red-500 text-red-200": !!item().clip.muted,
                  }}
                  onClick={() => props.onToggleClipMute(item().clip.id)}
                  aria-label={item().clip.muted ? "Unmute" : "Mute"} title="Mute clip" aria-pressed={!!item().clip.muted}
                >
                  <UiIcon name="mute" />
                </button>
                <button
                  class={buttonClass}
                  classList={{
                    "border-(--color-accent) text-(--color-accent-bright)":
                      !!item().clip.loop,
                  }}
                  onClick={() => props.onToggleClipLoop(item().clip.id)}
                  aria-pressed={!!item().clip.loop}
                 aria-label="Loop" title="Loop"><UiIcon name="loop" /></button>
              </>
            )}
          </Show>
          <button class={buttonClass} onClick={props.onDuplicateClips} aria-label="Duplicate" title="Duplicate"><UiIcon name="duplicate" /></button>
          <Show when={clipParent()}>
            {(track) => (
              <>
              <button class={buttonClass} onClick={() => props.onOpenMotion(track().id)} aria-label="Motion" title="Motion"><UiIcon name="wave" /></button>
              <button
                class={buttonClass}
                onClick={() => props.onBrowseSound(track().id)}
               aria-label="Sound" title="Sound"><UiIcon name="sound" /></button>
              </>
            )}
          </Show>
        </Show>

        <span class="h-5 w-px shrink-0 bg-(--color-border)" />
        <button class={buttonClass} onClick={props.onAddInstrument} aria-label="+ Instrument" title="+ Instrument"><UiIcon name="plus" /></button>
        <button class={buttonClass} onClick={props.onAddSample} aria-label="+ Sample" title="+ Sample"><UiIcon name="sound" /></button>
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
