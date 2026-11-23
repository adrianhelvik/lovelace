import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import SoundPicker from "../components/SoundPicker";
import "../styles.css";

// Nothing plays here. The picker shows its play button and keyboard because
// it receives handlers for them.
function Page() {
  const [favourites, setFavourites] = createSignal<ReadonlySet<string>>(new Set(["Reese Bass", "Glass Pad"]));
  return (
    <SoundPicker title="New track" chooseLabel="Add track"
      onAudition={() => {}} onStopAudition={() => {}} onPlayKeys={() => {}}
      favourites={favourites()}
      onToggleFavourite={(name) => setFavourites((cur) => { const next = new Set(cur); if (!next.delete(name)) next.add(name); return next; })}
      onAddAudioTrack={() => {}} onImportAudio={() => {}}
      onChoose={(sound) => console.log("picked", sound)} onClose={() => {}} />
  );
}

render(() => <Page />, document.getElementById("root")!);
