#!/usr/bin/env node
// Orçamento de JS inicial do painel (escopo, seção 8.1): até 150 KB comprimido.
//
// Para cada rota, soma o gzip de todo JS que o navegador baixa até a primeira
// tela: os módulos referenciados no index.html, o layout raiz (nodes/0), o nó
// da rota e todos os imports estáticos deles. Imports dinâmicos (`import()`)
// ficam de fora, porque só carregam sob demanda. Falha se a pior rota passar
// do limite.
//
// Uso: node scripts/check-bundle-size.mjs <pasta-build> <limite-em-KB>

import { readFileSync, readdirSync, existsSync } from 'node:fs';
import { dirname, join, posix, relative, resolve } from 'node:path';
import { gzipSync } from 'node:zlib';

const [buildDir = 'web/build', limitArg = '150'] = process.argv.slice(2);
const limitBytes = Number(limitArg) * 1024;
const root = resolve(buildDir);
const immutable = join(root, '_app', 'immutable');

if (!existsSync(join(root, 'index.html')) || !existsSync(immutable)) {
	console.error(`Build não encontrado em ${root}. Rode \`npm run build\` em web/.`);
	process.exit(2);
}

const gzCache = new Map();
const gz = (file) => {
	if (!gzCache.has(file)) gzCache.set(file, gzipSync(readFileSync(file), { level: 9 }).length);
	return gzCache.get(file);
};

const STATIC_IMPORT = /(?:^|[;\s}])(?:import|export)\s*(?:[\w*{}\s,$]+from\s*)?["']([^"']+\.js)["']/g;

function staticDeps(file, seen = new Set()) {
	if (seen.has(file)) return seen;
	seen.add(file);
	const src = readFileSync(file, 'utf8');
	for (const m of src.matchAll(STATIC_IMPORT)) {
		const spec = m[1];
		if (!spec.startsWith('.')) continue;
		const dep = resolve(dirname(file), spec);
		if (existsSync(dep)) staticDeps(dep, seen);
	}
	return seen;
}

const html = readFileSync(join(root, 'index.html'), 'utf8');
const entries = [...new Set([...html.matchAll(/["'(]\.?\/?(_app\/immutable\/[^"')]+\.js)["')]/g)].map((m) =>
	join(root, m[1])
))];
const nodesDir = join(immutable, 'nodes');
const nodes = existsSync(nodesDir)
	? readdirSync(nodesDir)
			.filter((f) => f.endsWith('.js'))
			.map((f) => ({ index: Number(f.split('.')[0]), file: join(nodesDir, f) }))
	: [];
const layout = nodes.find((n) => n.index === 0);

const base = new Set();
for (const e of [...entries, ...(layout ? [layout.file] : [])]) staticDeps(e, base);

const routes = nodes.filter((n) => n.index >= 2);
const report = (routes.length ? routes : [{ index: -1, file: null }]).map((n) => {
	const files = new Set(base);
	if (n.file) staticDeps(n.file, files);
	const bytes = [...files].reduce((sum, f) => sum + gz(f), 0);
	return { node: n.index, files: files.size, bytes };
});

const allJs = [];
(function walk(dir) {
	for (const ent of readdirSync(dir, { withFileTypes: true })) {
		const p = join(dir, ent.name);
		if (ent.isDirectory()) walk(p);
		else if (ent.name.endsWith('.js')) allJs.push(p);
	}
})(immutable);
const total = allJs.reduce((s, f) => s + gz(f), 0);

const kb = (b) => `${(b / 1024).toFixed(1)} KB`;
console.log(`Orçamento de JS inicial: ${kb(limitBytes)} (gzip)`);
console.log(`Entradas do index.html: ${entries.map((e) => posix.normalize(relative(root, e))).join(', ')}`);
for (const r of report) {
	const label = r.node >= 0 ? `nodes/${r.node}` : 'casca';
	console.log(`  ${label.padEnd(10)} ${String(r.files).padStart(3)} arquivos  ${kb(r.bytes).padStart(9)}`);
}
console.log(`JS total do build (inclui sob demanda): ${kb(total)} em ${allJs.length} arquivos`);

const worst = report.reduce((a, b) => (b.bytes > a.bytes ? b : a));
if (worst.bytes > limitBytes) {
	console.error(`\n✗ JS inicial de ${kb(worst.bytes)} passa do limite de ${kb(limitBytes)}.`);
	process.exit(1);
}
console.log(`\n✓ Pior rota: ${kb(worst.bytes)} de ${kb(limitBytes)}.`);
