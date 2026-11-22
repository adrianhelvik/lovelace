import { failureReason } from "../failureReason";
import { For, Show, createMemo, createSignal, onCleanup, onMount, type JSX } from "solid-js";

import { fileName } from "../fileFeedback";
import {
  DEFAULT_PROFILE_ID,
  failedCheck,
  TONE_SCALE_DB,
  findingTracks,
  gainReductionRow,
  groupFindings,
  headlines,
  loudnessChart,
  maskingLabel,
  measuredRows,
  reportJson,
  resonanceLabel,
  sessionKey,
  statusLine,
  stemRows,
  stereoRows,
  toneBar,
  toneRows,
  formatDbValue,
  type CheckState,
  type Finding,
  type HeadlineState,
  type Profile,
  type Report,
} from "../mixCheck";
import { analyzeSession, loadAnalysisProfiles, pickReferenceFile } from "../project";
import type { Session } from "../types";
import { formatLufs } from "../units";
import UiIcon from "./UiIcon";

interface Props {
  session: Session;
  /** Select one track in the app, as a click on its header does. */
  onSelectTrack: (trackId: number) => void;
}

interface Checked {
  session: Session;
  key: string;
  profileId: string;
  referencePath: string | null;
}

const CHART_WIDTH = 348;
const CHART_HEIGHT = 72;

const heading = "text-[10px] font-medium uppercase tracking-wider text-(--color-text-muted)";
const STATE_TEXT: Record<HeadlineState, string> = { problem: "Problem", check: "Check", fine: "Fine" };
const STATE_COLOUR: Record<HeadlineState, string> = {
  problem: "var(--color-danger)",
  check: "var(--color-warning)",
  fine: "var(--color-meter-safe)",
};

/** The Mix Check panel, one tab of the right dock. A check renders the song and
 *  measures it. The panel shows the measurements and the books' advice. It
 *  runs a check only when the Check button is pressed. */
export default function MixCheckPanel(props: Props): JSX.Element {
  const [profiles, setProfiles] = createSignal<Profile[]>([]);
  const [profileId, setProfileId] = createSignal(DEFAULT_PROFILE_ID);
  const [referencePath, setReferencePath] = createSignal<string | null>(null);
  const [state, setState] = createSignal<CheckState>({ kind: "idle" });
  const [failure, setFailure] = createSignal("");
  const [report, setReport] = createSignal<Report | null>(null);
  const [checked, setChecked] = createSignal<Checked | null>(null);
  const [now, setNow] = createSignal(Date.now());
  const [copyStatus, setCopyStatus] = createSignal("");

  onMount(() => {
    loadAnalysisProfiles().then(setProfiles, (error) => console.error("couldn't load the analysis profiles", error));
    const timer = setInterval(() => setNow(Date.now()), 30_000);
    onCleanup(() => clearInterval(timer));
  });

  const profileOptions = () => (profiles().length > 0 ? profiles() : [{ id: DEFAULT_PROFILE_ID, name: "Streaming" }]);
  const checkedProfile = () => {
    const id = report()?.profile.id;
    return profiles().find((p) => p.id === id);
  };

  const songChanged = createMemo(() => {
    const last = checked();
    if (!last || last.session === props.session) return false;
    return sessionKey(props.session) !== last.key;
  });
  const settingsChanged = () => {
    const last = checked();
    return last != null && (last.profileId !== profileId() || last.referencePath !== referencePath());
  };
  const status = () => statusLine({ state: state(), now: now(), songChanged: songChanged(), settingsChanged: settingsChanged() });
  const running = () => state().kind === "running";

  async function check() {
    if (running()) return;
    const session = props.session;
    const chosen = { profileId: profileId(), referencePath: referencePath() };
    setState({ kind: "running" });
    try {
      const result = await analyzeSession(session, chosen.profileId, chosen.referencePath);
      setReport(result);
      setChecked({ session, key: sessionKey(session), ...chosen });
      setNow(Date.now());
      setState({ kind: "done", checkedAt: Date.now() });
    } catch (error) {
      console.error("mix check failed", error);
      setFailure(error instanceof Error ? error.message : String(error));
      setState(failedCheck(error));
    }
  }

  async function chooseReference() {
    const path = await pickReferenceFile();
    if (path) setReferencePath(path);
  }

  async function copyReport() {
    const current = report();
    if (!current) return;
    try {
      await navigator.clipboard.writeText(reportJson(current));
      setCopyStatus("Copied the report.");
    } catch (error) {
      console.error("couldn't copy the report", error);
      setCopyStatus(`Couldn't copy the report.${failureReason(error)}`);
    }
  }

  return (
    <section
      class="flex w-full min-w-0 flex-col min-h-0 bg-(--color-surface) text-xs"
      aria-labelledby="mix-check-title"
    >
      <header class="flex shrink-0 flex-col gap-2 border-b border-(--color-border) px-3 py-2.5">
        <div class="flex items-center gap-2">
          <h2 id="mix-check-title" class="text-sm font-semibold">Mix check</h2>
        </div>
        <div class="flex items-center gap-1.5">
          <label class="flex min-w-0 items-center gap-1.5">
            <span class="sr-only">Profile</span>
            <select
              class="min-w-0 rounded border border-(--color-border) bg-(--color-bg) px-1.5 py-1 text-xs text-(--color-text) outline-none focus:border-(--color-accent)"
              aria-label="Profile"
              value={profileId()}
              onChange={(event) => setProfileId(event.currentTarget.value)}
            >
              <For each={profileOptions()}>{(profile) => <option value={profile.id}>{profile.name}</option>}</For>
            </select>
          </label>
          <button class="chip-button hover:chip-button-hover" onClick={() => void chooseReference()} title="Compare the mix with a song in the same style">
            Reference…
          </button>
          <button
            class="ml-auto rounded-md bg-(--color-accent)/20 px-3 py-1.5 text-xs font-medium text-(--color-accent-bright) disabled:opacity-40"
            disabled={running()}
            onClick={() => void check()}
          >
            Check
          </button>
        </div>
        <Show when={referencePath()}>
          {(path) => (
            <div class="flex items-center gap-1.5 text-(--color-text-dim)">
              <span class="text-(--color-text-muted)">Reference</span>
              <span class="min-w-0 truncate font-medium text-(--color-text)" title={path()}>{fileName(path())}</span>
              <button class="icon-button grid h-5 w-5 place-items-center rounded" aria-label="Clear the reference" onClick={() => setReferencePath(null)}>
                <UiIcon name="close" size={12} />
              </button>
            </div>
          )}
        </Show>
        <p
          role="status"
          classList={{
            "text-(--color-danger)": state().kind === "failed",
            "text-(--color-warning)": state().kind === "done" && (songChanged() || settingsChanged()),
            "text-(--color-text-dim)": state().kind !== "failed" && !(state().kind === "done" && (songChanged() || settingsChanged())),
          }}
          title={state().kind === "failed" ? failure() : undefined}
        >
          {status()}
        </p>
      </header>

      <Show when={report()}>
        {(r) => (
          <div class="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto px-3 py-3">
            <Headlines report={r()} profile={checkedProfile()} />
            <Findings report={r()} session={props.session} onSelectTrack={props.onSelectTrack} />
            <Tone report={r()} />
            <Show when={r().stereo}>
              {(stereo) => (
                <section class="flex flex-col gap-1.5" aria-labelledby="mix-check-stereo">
                  <h3 id="mix-check-stereo" class={heading}>Stereo</h3>
                  <dl class="grid grid-cols-[1fr_auto] gap-x-3 gap-y-1">
                    <For each={stereoRows(stereo())}>{(row) => (
                      <>
                        <dt class="text-(--color-text-dim)" title={row.hint}>{row.label}</dt>
                        <dd class="text-right font-mono tabular text-(--color-text)">{row.value}</dd>
                      </>
                    )}</For>
                  </dl>
                </section>
              )}
            </Show>
            <Show when={r().stems}>
              {(stems) => (
                <section class="flex flex-col gap-1.5" aria-labelledby="mix-check-tracks">
                  <h3 id="mix-check-tracks" class={heading}>Tracks</h3>
                  <ul class="flex flex-col">
                    <For each={stemRows(stems(), props.session.tracks)}>{(row) => (
                      <li>
                        <button
                          class="grid w-full grid-cols-[1fr_auto_auto_auto] items-baseline gap-x-3 rounded px-1.5 py-1 text-left hover:bg-(--color-hover) disabled:cursor-default disabled:hover:bg-transparent"
                          disabled={row.trackId == null}
                          title={row.trackId == null ? "No track in the song has this name." : `Select ${row.name}`}
                          onClick={() => row.trackId != null && props.onSelectTrack(row.trackId)}
                        >
                          <span class="min-w-0 truncate text-(--color-text)">{row.name}</span>
                          <span class="font-mono tabular text-(--color-text-dim)">{row.loudness}</span>
                          <span class="font-mono tabular text-(--color-text-dim)" title="True peak of the track, before the master chain">{row.truePeak}</span>
                          <span class="w-[9ch] text-right text-(--color-text-muted)">{row.strongest ?? "–"}</span>
                        </button>
                      </li>
                    )}</For>
                  </ul>
                  <Show when={stems().masking.length > 0}>
                    <div class="flex flex-col gap-0.5 pt-1">
                      <h4 class="text-(--color-text-muted)">Strong in the same range at the same time</h4>
                      <ul class="flex flex-col gap-0.5 text-(--color-text-dim)">
                        <For each={stems().masking}>{(m) => <li>{maskingLabel(m)}</li>}</For>
                      </ul>
                    </div>
                  </Show>
                </section>
              )}
            </Show>
            <OverTime report={r()} profile={checkedProfile()} />
            <Show when={r().gain_reduction.length > 0}>
              <section class="flex flex-col gap-1.5" aria-labelledby="mix-check-gain-reduction">
                <h3 id="mix-check-gain-reduction" class={heading}>Gain reduction</h3>
                <dl class="flex flex-col gap-1">
                  <For each={r().gain_reduction.map(gainReductionRow)}>{(row) => (
                    <div title={row.hint}>
                      <dt class="text-(--color-text)">{row.label}</dt>
                      <dd class="text-(--color-text-dim)">{row.value}</dd>
                    </div>
                  )}</For>
                </dl>
              </section>
            </Show>
          </div>
        )}
      </Show>
      <Show when={!report()}>
        <div class="flex-1" />
      </Show>

      <footer class="flex shrink-0 items-center gap-2 border-t border-(--color-border) px-3 py-2">
        <button class="chip-button hover:chip-button-hover" disabled={!report()} onClick={() => void copyReport()}>
          Copy report as JSON
        </button>
        <span class="text-(--color-text-muted)" role="status">{copyStatus()}</span>
      </footer>
    </section>
  );
}

function StateMark(props: { state: HeadlineState }): JSX.Element {
  return (
    <span class="inline-flex items-center gap-1 text-[10px]" style={{ color: STATE_COLOUR[props.state] }}>
      <span class="inline-block h-1.5 w-1.5 rounded-full" style={{ background: STATE_COLOUR[props.state] }} aria-hidden="true" />
      {STATE_TEXT[props.state]}
    </span>
  );
}

function Headlines(props: { report: Report; profile: Profile | undefined }): JSX.Element {
  return (
    <section aria-label="Headline numbers">
      <dl class="grid grid-cols-2 gap-1.5">
        <For each={headlines(props.report, props.profile)}>{(h) => (
          <div
            class="flex flex-col gap-0.5 rounded-md border border-(--color-border) bg-(--color-bg)/60 px-2 py-1.5"
            style={{ "box-shadow": `inset 3px 0 0 ${STATE_COLOUR[h.state]}` }}
            data-state={h.state}
            aria-label={h.label}
          >
            <dt class="flex items-center justify-between gap-1">
              <span class="text-[10px] uppercase tracking-wider text-(--color-text-muted)">{h.label}</span>
              <StateMark state={h.state} />
            </dt>
            <dd class="font-mono tabular text-sm text-(--color-text)">{h.value}</dd>
            <Show when={h.target}>{(target) => <dd class="text-[10px] text-(--color-text-muted)">{target()}</dd>}</Show>
          </div>
        )}</For>
      </dl>
    </section>
  );
}

function Findings(props: { report: Report; session: Session; onSelectTrack: (trackId: number) => void }): JSX.Element {
  const groups = () => groupFindings(props.report.findings);
  const [notesOpen, setNotesOpen] = createSignal(false);
  return (
    <section class="flex flex-col gap-3" aria-label="Findings">
      <Show when={groups().problems.length > 0}>
        <FindingGroup title="Problems" findings={groups().problems} {...props} />
      </Show>
      <Show when={groups().checks.length > 0}>
        <FindingGroup title="Check" findings={groups().checks} {...props} />
      </Show>
      <Show when={groups().notes.length > 0}>
        <div class="flex flex-col gap-1">
          <button
            class="flex items-center gap-1.5 text-left"
            aria-expanded={notesOpen()}
            onClick={() => setNotesOpen((open) => !open)}
          >
            <span class={heading}>Notes</span>
            <span class="font-mono text-[10px] text-(--color-text-muted)">{groups().notes.length}</span>
            <span class="ml-auto text-[10px] text-(--color-text-muted)">{notesOpen() ? "Hide" : "Show"}</span>
          </button>
          <Show when={notesOpen()}>
            <FindingList findings={groups().notes} {...props} />
          </Show>
        </div>
      </Show>
    </section>
  );
}

function FindingGroup(props: { title: string; findings: Finding[]; report: Report; session: Session; onSelectTrack: (trackId: number) => void }): JSX.Element {
  return (
    <div class="flex flex-col gap-1">
      <h3 class={heading}>{props.title} <span class="font-mono">{props.findings.length}</span></h3>
      <FindingList {...props} />
    </div>
  );
}

function FindingList(props: { findings: Finding[]; report: Report; session: Session; onSelectTrack: (trackId: number) => void }): JSX.Element {
  return (
    <ul class="flex flex-col gap-1">
      <For each={props.findings}>{(finding) => <FindingRow finding={finding} report={props.report} session={props.session} onSelectTrack={props.onSelectTrack} />}</For>
    </ul>
  );
}

function FindingRow(props: { finding: Finding; report: Report; session: Session; onSelectTrack: (trackId: number) => void }): JSX.Element {
  const [open, setOpen] = createSignal(false);
  const tracks = () => findingTracks(props.finding, props.session.tracks);
  const colour = () => (props.finding.level === "problem" ? STATE_COLOUR.problem : props.finding.level === "check" ? STATE_COLOUR.check : "var(--color-border-strong)");
  return (
    <li class="rounded-md border border-(--color-border) bg-(--color-bg)/40" style={{ "box-shadow": `inset 3px 0 0 ${colour()}` }}>
      <button class="w-full px-2.5 py-1.5 text-left text-(--color-text) hover:bg-(--color-hover)" aria-expanded={open()} onClick={() => setOpen((v) => !v)}>
        {props.finding.finding}
      </button>
      <Show when={open()}>
        <div class="flex flex-col gap-2 px-2.5 pb-2 text-(--color-text-dim)">
          <p>{props.finding.advice}</p>
          <Show when={Object.keys(props.finding.measured).length > 0}>
            <dl class="grid grid-cols-[1fr_auto] gap-x-3 gap-y-0.5" aria-label="Measured">
              <For each={measuredRows(props.finding.measured)}>{(row) => (
                <>
                  <dt class="text-(--color-text-muted)">{row.label}</dt>
                  <dd class="text-right font-mono tabular text-(--color-text)">{row.value}</dd>
                </>
              )}</For>
            </dl>
          </Show>
          <Show when={props.finding.sources.length > 0}>
            <ul class="flex flex-col gap-0.5 text-[11px] text-(--color-text-muted)" aria-label="Sources">
              <For each={props.finding.sources}>{(source) => <li>{source}</li>}</For>
            </ul>
          </Show>
          <p class="text-[11px]"><span class="text-(--color-text-muted)">Can't judge: </span>{props.finding.cannot_judge}</p>
          <Show when={tracks().length > 0}>
            <div class="flex flex-wrap gap-1.5">
              <For each={tracks()}>{(track) => (
                <button class="chip-button hover:chip-button-hover" aria-label={`Show track ${track.name}`} onClick={() => props.onSelectTrack(track.trackId)}>
                  {tracks().length === 1 ? "Show track" : `Show ${track.name}`}
                </button>
              )}</For>
            </div>
          </Show>
        </div>
      </Show>
    </li>
  );
}

function ToneBar(props: { db: number; colour: string; thin?: boolean; label: string }): JSX.Element {
  const bar = () => toneBar(props.db);
  return (
    <div
      class="absolute rounded-sm"
      classList={{ "inset-y-0": !props.thin, "bottom-0 h-1": !!props.thin }}
      style={{ left: `${bar().left * 100}%`, width: `${bar().width * 100}%`, background: props.colour }}
      role="img"
      aria-label={props.label}
    />
  );
}

function Tone(props: { report: Report }): JSX.Element {
  const rows = () => toneRows(props.report);
  const tolerance = () => props.report.tone.target.range_tolerance_db;
  const hasReference = () => props.report.reference != null;
  const zone = () => Math.min(1, tolerance() / TONE_SCALE_DB) / 2;
  return (
    <section class="flex flex-col gap-1.5" aria-labelledby="mix-check-tone">
      <h3 id="mix-check-tone" class={heading}>Tone</h3>
      <p class="text-[11px] text-(--color-text-muted)">
        How far each range sits from the profile's line, in dB. The shaded part is within {formatDbValue(tolerance())}.
        <Show when={rows().some((row) => !row.judged)}> The profile does not judge the ranges in grey.</Show>
        <Show when={hasReference()}> The thin blue bar is the distance from the reference.</Show>
      </p>
      <ul class="flex flex-col gap-1">
        <For each={rows()}>{(row) => (
          <li class="grid grid-cols-[5.5rem_1fr_4.5rem] items-center gap-2">
            <span class="text-(--color-text-dim)">{row.name}</span>
            <div class="relative h-3 rounded-sm bg-(--color-meter-track)">
              <div class="absolute inset-y-0 bg-(--color-hover)" style={{ left: `${(0.5 - zone()) * 100}%`, width: `${zone() * 200}%` }} aria-hidden="true" />
              <Show when={row.fromLine != null}>
                <ToneBar db={row.fromLine!}
                  colour={!row.judged ? "var(--color-border-strong)" : row.outsideTolerance ? "var(--color-warning)" : "var(--color-accent)"}
                  label={`${row.name}: ${formatDbValue(row.fromLine!, true)} from the line${row.judged ? "" : ", not judged"}`} />
              </Show>
              <Show when={row.fromReference != null}>
                <ToneBar thin db={row.fromReference!} colour="var(--color-bus)" label={`${row.name}: ${formatDbValue(row.fromReference!, true)} from the reference`} />
              </Show>
              <div class="absolute inset-y-0 left-1/2 w-px bg-(--color-text-muted)" aria-hidden="true" />
            </div>
            <span class="text-right font-mono tabular text-[11px]" classList={{ "text-(--color-text)": row.judged, "text-(--color-text-muted)": !row.judged }}
              data-judged={row.judged ? undefined : "false"}>
              {row.fromLine == null ? "–" : formatDbValue(row.fromLine, true)}
            </span>
          </li>
        )}</For>
      </ul>
      <Show when={props.report.tone.resonances.length > 0}>
        <div class="flex flex-col gap-0.5 pt-1">
          <h4 class="text-(--color-text-muted)">Narrow peaks</h4>
          <ul class="flex flex-wrap gap-x-3 gap-y-0.5 font-mono tabular text-(--color-text-dim)">
            <For each={props.report.tone.resonances}>{(r) => <li title={`Nearest note ${r.note}`}>{resonanceLabel(r)}</li>}</For>
          </ul>
        </div>
      </Show>
    </section>
  );
}

function OverTime(props: { report: Report; profile: Profile | undefined }): JSX.Element {
  const chart = () => loudnessChart(props.report, props.profile?.loudness.target_lufs ?? null, CHART_WIDTH, CHART_HEIGHT);
  const unit = () => (props.report.over_time.grid === "bars" ? "per bar" : `per ${props.report.over_time.window_s ?? 3} s`);
  return (
    <Show when={chart()}>
      {(c) => (
        <section class="flex flex-col gap-1.5" aria-labelledby="mix-check-over-time">
          <h3 id="mix-check-over-time" class={heading}>Over time</h3>
          <p class="text-[11px] text-(--color-text-muted)">Loudness {unit()}, from {formatLufs(c().bottomLufs)} to {formatLufs(c().topLufs)}.</p>
          <svg viewBox={`0 0 ${c().width} ${c().height + 12}`} class="w-full" role="img" aria-label={`Loudness ${unit()}`}>
            <g transform="translate(0 12)">
              <rect x="0" y="0" width={c().width} height={c().height} fill="var(--color-meter-track)" />
              <For each={c().bars}>{(bar) => (
                <rect x={bar.x} y={bar.y} width={bar.width} height={bar.height} fill="var(--color-accent)" opacity="0.8">
                  <title>{bar.label}</title>
                </rect>
              )}</For>
              <Show when={c().targetY != null}>
                <line x1="0" x2={c().width} y1={c().targetY!} y2={c().targetY!} stroke="var(--color-text-muted)" stroke-dasharray="3 3" />
              </Show>
              <For each={c().sections}>{(section) => (
                <line x1={section.x} x2={section.x} y1="0" y2={c().height} stroke="var(--color-marker)" stroke-width="1" />
              )}</For>
            </g>
            <For each={c().sections}>{(section) => (
              <text x={section.x + 2} y="9" font-size="9" fill="var(--color-marker)">{section.name}</text>
            )}</For>
          </svg>
          <Show when={c().targetY != null}>
            <p class="text-[11px] text-(--color-text-muted)">The dashed line is the profile's target.</p>
          </Show>
        </section>
      )}
    </Show>
  );
}
