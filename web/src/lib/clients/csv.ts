/** Leitura de CSV exportado de outros sistemas (Excel pt-BR usa `;`). */
export function parseCsv(text: string): string[][] {
	const src = text.replace(/^﻿/, '');
	const firstLine = src.split(/\r?\n/, 1)[0] ?? '';
	const sep = (firstLine.match(/;/g)?.length ?? 0) > (firstLine.match(/,/g)?.length ?? 0) ? ';' : ',';
	const rows: string[][] = [];
	let row: string[] = [];
	let cell = '';
	let quoted = false;
	for (let i = 0; i < src.length; i++) {
		const ch = src[i]!;
		if (quoted) {
			if (ch === '"' && src[i + 1] === '"') { cell += '"'; i++; }
			else if (ch === '"') quoted = false;
			else cell += ch;
		} else if (ch === '"') quoted = true;
		else if (ch === sep) { row.push(cell); cell = ''; }
		else if (ch === '\n' || ch === '\r') {
			if (ch === '\r' && src[i + 1] === '\n') i++;
			row.push(cell); cell = '';
			if (row.some((c) => c.trim())) rows.push(row);
			row = [];
		} else cell += ch;
	}
	row.push(cell);
	if (row.some((c) => c.trim())) rows.push(row);
	return rows;
}

const norm = (s: string) => s.normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase().trim();

const COLS: Record<string, string[]> = {
	full_name: ['nome', 'nome completo', 'cliente', 'name'],
	phone: ['celular', 'telefone', 'whatsapp', 'fone', 'phone', 'telefone 1'],
	email: ['email', 'e-mail'],
	birthday: ['aniversario', 'nascimento', 'data de nascimento', 'data nascimento'],
	document: ['cpf', 'documento'],
	gender: ['sexo', 'genero'],
	tags: ['etiquetas', 'tags', 'grupo'],
	notes: ['observacoes', 'observacao', 'obs'],
	credit_cents: ['credito', 'saldo'],
	debt_cents: ['debito', 'divida', 'fiado']
};

function cents(s: string): number | null {
	const t = s.replace(/[R$\s.]/g, '').replace(',', '.');
	const n = Number(t);
	return t && Number.isFinite(n) ? Math.round(n * 100) : null;
}

/** Mapeia o cabeçalho da planilha para os campos da importação. */
export function mapImportRows(rows: string[][]) {
	const [head, ...data] = rows;
	if (!head) return [];
	const idx: Record<string, number> = {};
	head.forEach((h, i) => {
		const k = Object.entries(COLS).find(([, names]) => names.includes(norm(h)))?.[0];
		if (k && idx[k] === undefined) idx[k] = i;
	});
	if (idx.full_name === undefined) return [];
	const v = (r: string[], k: string) => (idx[k] !== undefined ? (r[idx[k]!] ?? '').trim() : '');
	return data.map((r) => ({
		full_name: v(r, 'full_name'),
		phone: v(r, 'phone') || null,
		email: v(r, 'email') || null,
		birthday: v(r, 'birthday') || null,
		document: v(r, 'document') || null,
		gender: v(r, 'gender') || null,
		tags: v(r, 'tags').split(/[,|]/).map((t) => t.trim()).filter(Boolean),
		notes: v(r, 'notes') || null,
		credit_cents: cents(v(r, 'credit_cents')),
		debt_cents: cents(v(r, 'debt_cents'))
	}));
}
