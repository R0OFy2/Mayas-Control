/** Mapeia planilhas de serviços ou produtos de outros sistemas. */
const norm = (s: string) => s.normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase().trim();

const COLS: Record<string, string[]> = {
	name: ['nome', 'servico', 'produto', 'descricao do servico', 'name'],
	category: ['categoria', 'grupo', 'category'],
	price: ['preco', 'valor', 'preco de venda', 'price'],
	duration: ['duracao', 'tempo', 'duracao (min)', 'minutos'],
	commission: ['comissao', 'comissao (%)', '% comissao'],
	description: ['descricao', 'observacao'],
	brand: ['marca', 'fabricante'],
	cost: ['custo', 'preco de custo'],
	measure: ['unidade', 'un. consumo', 'unidade de consumo'],
	content: ['conteudo', 'conteudo da embalagem', 'quantidade por embalagem'],
	min_stock: ['estoque minimo', 'minimo'],
	barcode: ['codigo de barras', 'ean', 'gtin', 'barcode']
};

function cents(s: string): number | null {
	const t = s.replace(/[R$\s]/g, '');
	if (!t) return null;
	const n = Number(t.includes(',') ? t.replace(/\./g, '').replace(',', '.') : t);
	return Number.isFinite(n) ? Math.round(n * 100) : null;
}
function milli(s: string): number | null {
	const t = s.replace(/[^\d,.]/g, '');
	if (!t) return null;
	const n = Number(t.includes(',') ? t.replace(/\./g, '').replace(',', '.') : t);
	return Number.isFinite(n) ? Math.round(n * 1000) : null;
}
/** "1h30", "90", "01:30" -> minutos. */
function minutes(s: string): number | null {
	const t = s.trim().toLowerCase();
	if (!t) return null;
	const hm = t.match(/^(\d+)\s*[h:]\s*(\d*)/);
	if (hm) return Number(hm[1]) * 60 + Number(hm[2] || 0);
	const n = Number(t.replace(/\D/g, ''));
	return n || null;
}

export function mapCatalogRows(rows: string[][]) {
	const [head, ...data] = rows;
	if (!head) return [];
	const idx: Record<string, number> = {};
	head.forEach((h, i) => {
		const k = Object.entries(COLS).find(([, names]) => names.includes(norm(h)))?.[0];
		if (k && idx[k] === undefined) idx[k] = i;
	});
	if (idx.name === undefined) return [];
	const v = (r: string[], k: string) => (idx[k] !== undefined ? (r[idx[k]!] ?? '').trim() : '');
	return data.map((r) => {
		const com = v(r, 'commission').replace('%', '');
		return {
			name: v(r, 'name'),
			category: v(r, 'category') || null,
			price_cents: cents(v(r, 'price')),
			duration_min: minutes(v(r, 'duration')),
			commission_bp: com ? Math.round(Number(com.replace(',', '.')) * 100) : null,
			description: v(r, 'description') || null,
			brand: v(r, 'brand') || null,
			cost_cents: cents(v(r, 'cost')),
			measure: v(r, 'measure').toLowerCase() || null,
			content_milli: milli(v(r, 'content')),
			min_stock_milli: milli(v(r, 'min_stock')),
			barcode: v(r, 'barcode') || null
		};
	});
}
