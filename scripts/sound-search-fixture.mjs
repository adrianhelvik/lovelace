// Generate public catalog metadata only; no project data or credentials.
import { readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
const require = createRequire(new URL('../daw/package.json', import.meta.url));
const ts = require('typescript');
const source = readFileSync(new URL('../daw/src/presets.ts', import.meta.url), 'utf8');
const js = ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.ESNext } }).outputText;
const { INSTRUMENT_PRESETS } = await import(`data:text/javascript;base64,${Buffer.from(js).toString('base64')}`);
const searchSource = readFileSync(new URL('../daw/src/soundSearch.ts', import.meta.url), 'utf8');
const searchJs = ts.transpileModule(searchSource, { compilerOptions: { module: ts.ModuleKind.ESNext } }).outputText;
const { localSoundSearchTokens, matchesLocalSoundSearch } = await import(`data:text/javascript;base64,${Buffer.from(searchJs).toString('base64')}`);
const candidates = INSTRUMENT_PRESETS.map(({name,category,description}, index) => ({id:`preset:${index}`,name,category,description}));
const queries = ['soft pluck, less metallic, short tail', 'a deep bass without a buzzy top', 'something airy that slowly blooms behind a melody'];
writeFileSync(process.argv[2], JSON.stringify({ candidates, queries }, null, 2));
for (const query of queries) {
  const exact = candidates.filter(p => matchesLocalSoundSearch(query, [p.name,p.description,p.category]));
  const tokens = localSoundSearchTokens(query);
  const loose = candidates.map(p => ({ name:p.name, score:tokens.filter(t=>`${p.name} ${p.description} ${p.category}`.toLowerCase().includes(t)).length }))
    .filter(p=>p.score>0).sort((a,b)=>b.score-a.score).slice(0,6);
  console.log(`Local all-word match: ${JSON.stringify(query)} → ${exact.map(p=>p.name).join(', ') || 'none'}`);
  console.log(`Loose keyword shortlist: ${loose.map(p=>p.name).join(', ') || 'none'}`);
}
