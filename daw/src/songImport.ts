import type { GraphSynth, LaceImport, ProjectDocument, Session } from "./types";
import { commitSongSession, validateProjectDocument } from "./projectDocument";
import { normalizePhraseWorkspace } from "./phraseWorkspace";

function graphIdentity(graph: GraphSynth): string {
  if (!graph.modified && graph.source != null) return graph.source;
  return JSON.stringify({ nodes: graph.nodes ?? [], mods: graph.mods ?? [], out: graph.out ?? "" });
}

export function mergeSessionDependencies(project: ProjectDocument, session: Session): { imports: LaceImport[]; graph_synths: GraphSynth[] } {
  const imports = project.imports.map((item) => ({ ...item, names: [...item.names] }));
  const symbols = new Map(imports.flatMap((item) => item.names.map((name) => [name, item.path] as const)));
  const graphs = [...project.graph_synths];
  for (const item of session.imports ?? []) {
    for (const name of item.names) {
      const existing = symbols.get(name);
      if (existing != null && existing !== item.path) {
        throw new Error(`Import ${name} already belongs to ${existing}; rename it before applying this source.`);
      }
      if (graphs.some((graph) => graph.name === name)) {
        throw new Error(`Import ${name} conflicts with a shared synth; rename it before applying this source.`);
      }
      symbols.set(name, item.path);
    }
    const prior = imports.find((candidate) => candidate.path === item.path);
    if (prior) prior.names = [...new Set([...prior.names, ...item.names])];
    else imports.push({ ...item, names: [...item.names] });
  }
  for (const graph of session.graph_synths ?? []) {
    if (symbols.has(graph.name)) throw new Error(`Synth ${graph.name} conflicts with a shared import; rename it before applying this source.`);
    const prior = graphs.find((candidate) => candidate.name === graph.name);
    if (prior && graphIdentity(prior) !== graphIdentity(graph)) {
      throw new Error(`Shared synth ${graph.name} already has a different definition; rename the imported synth before applying this source.`);
    }
    if (!prior) graphs.push(graph);
  }
  return { imports, graph_synths: graphs };
}

/** Replace one song from imported source without treating its asset IDs as
 * project-global identities. Existing shared material and inactive songs survive. */
export function importSongSession(project: ProjectDocument, songId: number, imported: Session): ProjectDocument {
  if (!project.songs.some((song) => song.id === songId)) throw new Error(`Song ${songId} no longer exists.`);
  // Reject dangling authored refs before migration could infer replacement content.
  const rawPatterns = new Set((imported.patterns ?? []).map((pattern) => pattern.id));
  const rawInstruments = new Set((imported.instruments ?? []).map((instrument) => instrument.id));
  for (const track of imported.tracks) for (const clip of track.clips) {
    if (clip.pattern_id != null && !rawPatterns.has(clip.pattern_id)) throw new Error(`Imported clip ${clip.id} references missing phrase ${clip.pattern_id}.`);
  }
  for (const pattern of imported.patterns ?? []) {
    if (pattern.instrument_id != null && !rawInstruments.has(pattern.instrument_id)) throw new Error(`Imported phrase ${pattern.id} references missing instrument ${pattern.instrument_id}.`);
  }
  const session = normalizePhraseWorkspace(imported);
  const dependencies = mergeSessionDependencies(project, session);
  let nextInstrumentId = Math.max(0, ...project.instruments.map(({ id }) => id)) + 1;
  let nextPatternId = Math.max(0, ...project.patterns.map(({ id }) => id)) + 1;
  const instrumentIds = new Map<number, number>();
  const newInstruments = (session.instruments ?? []).map((instrument) => {
    if (instrumentIds.has(instrument.id)) throw new Error(`Duplicate imported instrument ID ${instrument.id}.`);
    const id = nextInstrumentId++;
    instrumentIds.set(instrument.id, id);
    return { ...instrument, id };
  });
  const patternIds = new Map<number, number>();
  const newPatterns = (session.patterns ?? []).map((pattern) => {
    if (patternIds.has(pattern.id)) throw new Error(`Duplicate imported phrase ID ${pattern.id}.`);
    const id = nextPatternId++;
    patternIds.set(pattern.id, id);
    return { ...pattern, id, instrument_id: pattern.instrument_id == null ? undefined : instrumentIds.get(pattern.instrument_id) };
  });
  if (nextInstrumentId > 0x1_0000_0000 || nextPatternId > 0x1_0000_0000) throw new Error("Project asset IDs are exhausted.");
  const tracks = session.tracks.map((track) => ({ ...track, clips: track.clips.map((clip) => ({
    ...clip, pattern_id: clip.pattern_id == null ? undefined : patternIds.get(clip.pattern_id),
  })) }));
  const result = commitSongSession(project, songId, {
    ...session, tracks, ...dependencies,
    patterns: [...project.patterns, ...newPatterns],
    instruments: [...project.instruments, ...newInstruments],
    title: project.title, author: project.author, notes: project.notes,
  });
  const errors = validateProjectDocument(result);
  if (errors.length) throw new Error(`Imported song has invalid references: ${errors.map((error) => error.kind).join(", ")}.`);
  return result;
}
