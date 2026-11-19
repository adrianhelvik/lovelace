import { type JSX } from "solid-js";

const paths: Record<string, string> = {
  play: "m8 5 10 7-10 7Z", stop: "M6 6h12v12H6Z", pause: "M8 5v14M16 5v14", record: "M12 5a7 7 0 1 0 0 14 7 7 0 0 0 0-14Z",
  loop: "m17 3 4 4-4 4M21 7H7a4 4 0 0 0-4 4m4 10-4-4 4-4M3 17h14a4 4 0 0 0 4-4",
  metronome: "m9 3-5 17h16L15 3ZM12 15l6-9M9 17h6", marker: "M6 21V3h13l-3 4 3 4H6",
  settings: "M4 6h16M4 12h16M4 18h16M8 3v6M16 9v6M10 15v6", volume: "m4 9 5 0 5-4v14l-5-4H4ZM18 8a6 6 0 0 1 0 8",
  folder: "M3 7V5h7l2 3h9v12H3Z", sound: "M3 12h2l2-6 4 12 3-14 3 14 2-6h2", wave: "M2 12c3-13 7-13 10 0s7 13 10 0",
  constant: "M3 12h18",
  pulse: "M2 17V7h5v10h5V7h5v10h5", rise: "M3 19c10 0 8-14 18-14", fall: "M3 5c10 0 8 14 18 14",
  mixer: "M6 3v18M12 3v18M18 3v18M3 8h6M9 16h6M15 10h6", search: "M10 3a7 7 0 1 0 0 14 7 7 0 0 0 0-14Zm5 12 6 6",
  more: "M5 11v2M12 11v2M19 11v2", close: "m6 6 12 12M6 18 18 6", effects: "m13 2-9 12h7l-1 8 10-13h-7Z",
  pattern: "M3 5h7v4H3ZM14 5h7v4h-7ZM3 15h7v4H3ZM14 15h7v4h-7Z", grip: "M8 5v1M8 11v1M8 17v1M16 5v1M16 11v1M16 17v1",
  chevronLeft: "m14 5-7 7 7 7", chevronRight: "m10 5 7 7-7 7", grid: "M3 3h18v18H3ZM3 9h18M3 15h18M9 3v18M15 3v18",
  duplicate: "M8 8h12v12H8ZM4 16H3V3h13v1", trash: "M3 6h18M9 6V3h6v3M6 6l1 15h10l1-15M10 10v7M14 10v7",
  link: "M10 13a5 5 0 0 0 7.5.5l2-2a5 5 0 0 0-7-7l-1.1 1.1M14 11a5 5 0 0 0-7.5-.5l-2 2a5 5 0 0 0 7 7l1.1-1.1",
  plus: "M12 4v16M4 12h16", notes: "M9 17V5l11-2v12M9 8l11-2M9 17a3 2 0 1 1-6 0 3 2 0 0 1 6 0Zm11-2a3 2 0 1 1-6 0 3 2 0 0 1 6 0Z",
  undo: "m8 3-5 5 5 5M3 8h11a7 7 0 0 1 0 14", redo: "m16 3 5 5-5 5M21 8H10a7 7 0 0 0 0 14",
  expand: "M8 3H3v5M16 3h5v5M3 16v5h5M21 16v5h-5", fit: "M3 8V3h5M16 3h5v5M21 16v5h-5M8 21H3v-5M8 9h8v6H8Z",
  back: "M20 12H4m6-6-6 6 6 6", code: "m8 5-6 7 6 7m8-14 6 7-6 7M14 3l-4 18",
  mute: "m3 9 4 0 5-4v14l-5-4H3Zm13 0 6 6m-6 0 6-6", mic: "M9 5a3 3 0 0 1 6 0v7a3 3 0 0 1-6 0ZM6 10v2a6 6 0 0 0 12 0v-2M12 18v4M8 22h8",
  save: "M4 3h14l3 3v15H3V3ZM7 3v6h10V3M7 21v-8h10v8", sparkle: "m12 2 3 7 7 3-7 3-3 7-3-7-7-3 7-3Z",
};
export default function UiIcon(props: { name: string; size?: number; class?: string }): JSX.Element {
  return <svg width={props.size ?? 18} height={props.size ?? 18} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" class={props.class}><path d={paths[props.name] ?? paths.more} /></svg>;
}
