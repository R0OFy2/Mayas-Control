/** Tipos da API usados pelo front (espelham os esquemas do OpenAPI). */

export type Action = 'access' | 'create' | 'edit' | 'delete' | 'view_all' | 'special';
export type Module =
	| 'agenda' | 'clients' | 'catalog' | 'sales' | 'packages' | 'finance' | 'cash'
	| 'commissions' | 'team' | 'stock' | 'marketing' | 'reports' | 'settings' | 'audit';
export type Matrix = Partial<Record<Module, Action[]>>;

export type Preferences = { theme: 'auto' | 'light' | 'dark'; density: 'comfortable' | 'compact'; light_mode: boolean };

export type User = {
	id: string; tenant_id: string; email: string; full_name: string; role: string;
	phone: string | null; active: boolean; access_profile_id: string | null;
	permissions_override: Matrix | null; preferences: Preferences; last_login_at: string | null;
	created_at: string; version: number;
};

export type Company = {
	id: string; slug: string; status: string; name: string; legal_name: string | null;
	document: string | null; phone: string | null; email: string | null;
	address: Record<string, string>; business_type: string; currency: string; country: string;
	locale: string; timezone: string; default_theme: string; default_density: string;
	accent_color: string; onboarding: Record<string, string>; trial_ends_at: string | null; version: number;
};

export type Unit = { id: string; name: string; timezone: string | null; phone: string | null; address: Record<string, string>; version: number };
export type UnitRow = Unit & { professionals: number; open_cash: number; stock_items: number; allowed: boolean };
export type UnitsView = { units: UnitRow[]; can_manage: boolean; max_units: number | null; plan: string; current: string | null };
export type UnitTotals = { unit_id: string; name: string; revenue_cents: number; orders: number; clients: number; appointments: number; no_shows: number; stock_value_cents: number; low_stock: number; professionals: number };
export type UnitReport = { period: { from: string; to: string; today: string }; units: (UnitTotals & { ticket_cents: number; share_bp: number })[]; total: UnitTotals; total_ticket_cents: number };

export type Me = {
	user: User; tenant: Company; professional_id: string | null; is_owner: boolean;
	permissions: Matrix; unread_notifications: number; unread_conversations: number; support_unread: boolean; units: Unit[]; units_restricted: boolean;
	/** Recursos liberados para o salão (feature flags). */
	features: string[];
	/** Quem da equipe Mayas está em sessão de suporte. */
	support_staff: string | null;
};

export type Interval = { start: number; end: number };
export type Professional = {
	id: string; unit_id: string; user_id: string | null; display_name: string;
	takes_appointments: boolean; bookable_online: boolean; is_partner: boolean;
	receives_commission: boolean; is_stockist: boolean; active: boolean;
	phone: string | null; email: string | null; document: string | null; color: string; bio: string;
	sort_order: number; schedule: { days: Interval[][] }; created_at: string; version: number;
};

export type AccessProfile = { id: string; name: string; base_role: string; matrix: Matrix; is_system: boolean; version: number };

export type AuditEntry = {
	id: string; actor_id: string | null; actor_name: string | null; api_key_name?: string | null; staff_name?: string | null; action: string; entity_type: string;
	entity_id: string | null; before: unknown; after: unknown; occurred_at: string;
};

export type Notification = { id: string; event: string; title: string; body: string; link: string | null; read_at: string | null; created_at: string };

export type Address = { cep?: string; street?: string; number?: string; complement?: string; district?: string; city?: string; state?: string };

export type Client = {
	id: string; full_name: string; nickname: string | null; phone: string | null; phone2: string | null;
	email: string | null; birthday: string | null; gender: string | null; document: string | null; rg: string | null;
	address: Address; instagram: string | null; facebook: string | null; profession: string | null;
	referred_by_id: string | null; guardian_id: string | null; tags: string[]; default_discount_bp: number;
	notes: string; origin: string; blocked: boolean; anonymized_at: string | null; created_at: string; version: number;
};
export type Balances = { credit_cents: number; cashback_cents: number; debt_cents: number };
export type ClientMetrics = {
	days_since_last_visit: number | null; visits: number; revenue_cents: number; average_ticket_cents: number;
	cancellation_rate_bp: number; return_rate_bp: number;
};
export type Note = { id: string; author_id: string | null; author_name: string | null; body: string; pinned: boolean; created_at: string };
export type Sheet = {
	id: string; professional_id: string | null; professional_name: string | null; title: string; formula: string;
	products: { name: string; qty: string }[]; processing_minutes: number | null; notes: string; applied_on: string; version: number;
};
export type ConsentState = { purpose: string; label: string; granted: boolean };
export type ClientDetail = Client & {
	balances: Balances; metrics: ClientMetrics; dependents: Client[]; guardian: Client | null; referred_by: Client | null;
	last_sheet: Sheet | null; pinned_notes: Note[]; consents: ConsentState[]; rfm: ClientRfm | null;
};
export type Segment = 'champions' | 'loyal' | 'promising' | 'attention' | 'at_risk' | 'hibernating';
export type ClientRfm = { recency_days: number; frequency: number; monetary_cents: number; r: number; f: number; m: number; segment: Segment; label: string; advice: string };
export type SegmentRow = { segment: Segment; label: string; advice: string; clients: number; revenue_cents: number };
export type Segments = { computed_at: string | null; segments: SegmentRow[] };
export type ImageTerm = { id: string; client_id: string; scope: 'internal' | 'social'; term_text: string; term_hash: string; signer_name: string; signature_svg: string; signed_at: string; revoked_at: string | null };
export type GalleryPhoto = { id: string; kind: 'before' | 'after'; pair_id: string | null; caption: string; name: string; created_at: string };
export type Gallery = { term: ImageTerm | null; history: ImageTerm[]; photos: GalleryPhoto[] };
export type TermLink = { url: string; queued: boolean; expires_at: string };
export type PublicTerm = { salon: string; client_first_name: string; options: { scope: 'internal' | 'social'; title: string; text: string }[] };
export type SignedTerm = { salon: string; scope: 'internal' | 'social'; term_text: string; term_hash: string; signer_name: string; signed_at: string };
export type LedgerRow = { id: string; wallet: 'credit' | 'cashback' | 'debt'; amount_cents: number; expires_on: string | null; reason: string; source_type: string | null; created_at: string };
export type FileRow = { id: string; kind: string; name: string; content_type: string; size_bytes: number; created_at: string };
export type DuplicatePair = { a: Client; b: Client; reasons: string[] };
export type ImportReport = { created: number; skipped_duplicates: number; errors: { row: number; message: string }[] };

export type Category = { id: string; kind: 'service' | 'product'; name: string; color: string | null; sort_order: number; items: number; version: number };
export type Brand = { id: string; name: string; products: number };
export type Resource = { id: string; unit_id: string | null; name: string; kind: 'station' | 'room' | 'equipment'; quantity: number; active: boolean; version: number };
export type Fiscal = { service_code?: string | null; municipal_code?: string | null; cnae?: string | null; nbs?: string | null; ncm?: string | null; cest?: string | null; cfop?: string | null; approx_tax_bp?: number | null };
export type Service = {
	id: string; category_id: string | null; name: string; description: string; price_type: 'fixed' | 'from' | 'on_request';
	price_cents: number; additional_cost_cents: number; duration_min: number; processing_min: number; processing_offset_min: number;
	commission_kind: 'percent' | 'fixed'; commission_bp: number; commission_cents: number; commission_deducts_cost: boolean;
	bookable_online: boolean; photo_file_id: string | null; pre_care: string; post_care: string; return_days: number | null;
	return_message: string; fiscal: Fiscal; active: boolean; sort_order: number; products_cost_cents: number; created_at: string; version: number;
};
export type ServicePro = {
	professional_id: string; professional_name?: string | null; enabled: boolean; price_cents: number | null; duration_min: number | null;
	additional_cost_cents: number | null; commission_bp: number | null; bookable_online: boolean | null;
	effective?: { price_cents: number; duration_min: number; additional_cost_cents: number; bookable_online: boolean };
};
export type ServiceProduct = { product_id: string; name: string; measure: string; qty_milli: number; cost_cents: number };
export type Margin = { price_cents: number; products_cents: number; additional_cost_cents: number; commission_cents: number; fee_cents: number; margin_cents: number; margin_bp: number };
export type ServiceDetail = Service & { public_price: string; professionals: ServicePro[]; products: ServiceProduct[]; resource_ids: string[]; margin: Margin | null; min_price_cents: number | null; target_margin_bp: number };
export type Product = {
	id: string; category_id: string | null; brand_id: string | null; brand_name: string | null; name: string; description: string;
	sale_price_cents: number; cost_cents: number; professional_price_cents: number | null; measure: 'g' | 'ml' | 'un';
	content_milli: number; min_stock_milli: number; barcode: string | null; sku: string | null; sellable: boolean; for_use: boolean;
	commission_bp: number; photo_file_id: string | null; fiscal: Fiscal; active: boolean; used_by_services: number; created_at: string; version: number;
};

// ---- Agenda ----
export type ApptStatus = 'unconfirmed' | 'confirmed' | 'waiting' | 'in_service' | 'billed' | 'cancelled' | 'no_show';
export type AgendaSettings = {
	slot_min: number; day_start_min: number; day_end_min: number; status_colors: Record<string, string>;
	online_min_notice_min: number; online_max_days: number; online_cancel_hours: number;
};
export type AgendaItem = {
	id: string; appointment_id: string; service_id: string; service_name: string; professional_id: string;
	client_id: string | null; client_name: string | null; client_phone: string | null; status: ApptStatus; origin: string;
	day: string; start_min: number; duration_min: number; processing_offset_min: number; processing_min: number;
	price_cents: number; fit_in: boolean; notes: string; recurrence_id: string | null; order_id: string | null; appointment_version: number;
};
export type AgendaBlock = { id: string; professional_id: string | null; day: string; start_min: number; end_min: number; reason: string; recurrence_id: string | null };
export type AgendaPro = { id: string; display_name: string; color: string; agenda_group: string | null; days: { day: string; shifts: Interval[]; occupancy_bp: number }[] };
export type AgendaView = { items: AgendaItem[]; blocks: AgendaBlock[]; professionals: AgendaPro[]; settings: AgendaSettings; today: string; now_min: number; risk: RiskMark[] };
export type RiskBand = 'low' | 'medium' | 'high';
export type RiskMark = { appointment_id: string; bp: number; band: RiskBand };
export type NoShowSettings = { enabled: boolean; threshold_bp: number; deposit_bp: number; min_visits: number; auto_request: boolean };
export type NoShowView = { settings: NoShowSettings; salon_bp: number; salon_total: number; pix_ready: boolean; card_ready: boolean };
export type Deposit = { id: string; method: 'pix' | 'card'; amount_cents: number; status: 'pending' | 'paid' | 'expired'; expires_at: string; paid_at: string | null };
export type AppointmentRisk = {
	enabled: boolean; bp: number; band: RiskBand; reasons: string[]; history: { attended: number; no_show: number; late_cancel: number };
	requires_deposit: boolean; deposit_cents: number; deposit: Deposit | null; pix_ready: boolean; card_ready: boolean;
};
export type Appointment = {
	id: string; client_id: string | null; status: ApptStatus; origin: string; notes: string; recurrence_id: string | null; order_id: string | null;
	cancel_reason: string | null; reschedule_requested_at: string | null; created_by: string | null; created_by_name: string | null; created_at: string; version: number;
};
export type HistoryEntry = { action: string; actor_name: string | null; before: Record<string, unknown> | null; after: Record<string, unknown> | null; at: string };
export type OutboundMessage = { id: string; channel: string; recipient: string; kind: string; body: string; status: string; created_at: string; sent_at: string | null };
export type AppointmentDetail = Appointment & { items: AgendaItem[]; total_cents: number; history: HistoryEntry[]; messages: OutboundMessage[] };
export type Recurrence = { frequency: 'weekly' | 'monthly'; interval: number; count: number };
export type ProSlots = { professional_id: string; display_name: string; duration_min: number; price_cents: number; starts: number[] };
export type WaitEntry = {
	id: string; client_id: string; client_name: string; client_phone: string | null; service_id: string; service_name: string; duration_min: number;
	professional_id: string | null; from_date: string; to_date: string; period: 'any' | 'morning' | 'afternoon' | 'evening'; notes: string;
	status: 'waiting' | 'offered' | 'booked' | 'cancelled' | 'expired'; offered_at: string | null; offer_professional_id: string | null; offer_starts_at: string | null;
	appointment_id: string | null; created_at: string;
};
export type PublicOffer = { salon: string; client_first_name: string; service: string; professional: string; date: string; start_min: number; duration_min: number; state: 'open' | 'taken' | 'booked' };

// ---- Comandas ----
export type Order = {
	id: string; unit_id: string; number: number; client_id: string | null; client_name: string | null; client_phone: string | null;
	status: 'open' | 'billed' | 'cancelled'; notes: string; discount_cents: number; coupon_id: string | null; coupon_code: string | null; coupon_name: string | null; coupon_cents: number; subtotal_cents: number; item_discount_cents: number;
	courtesy_cents: number; total_cents: number; tip_cents: number; change_cents: number; debt_cents: number; opened_by: string | null;
	opened_by_name: string | null; billed_at: string | null; billed_by_name: string | null; cancelled_at: string | null; cancel_reason: string | null;
	items_cents: number; items_count: number; professional_names: string[]; created_at: string; version: number;
};
export type OrderItem = {
	id: string; order_id: string; kind: 'service' | 'product' | 'package'; service_id: string | null; product_id: string | null; description: string;
	package_template_id: string | null; package_item_id: string | null; package_name: string | null; membership_id: string | null; membership_name: string | null;
	promotion_id: string | null; promotion_name: string | null;
	professional_id: string | null; professional_name: string | null; assistant_id: string | null; assistant_name: string | null;
	qty_milli: number; unit_price_cents: number; discount_cents: number; courtesy: boolean; appointment_item_id: string | null;
	sort_order: number; general_discount_cents: number; net_cents: number; cost_cents: number; cashback_cents: number; version: number;
};
export type LineNet = { gross_cents: number; discount_cents: number; general_discount_cents: number; courtesy_cents: number; net_cents: number };
export type Totals = { subtotal_cents: number; item_discount_cents: number; general_discount_cents: number; courtesy_cents: number; total_cents: number; lines: LineNet[] };
export type OrderPayment = {
	id: string; kind: 'method' | 'credit' | 'cashback' | 'debt' | 'package' | 'coupon'; method_id: string | null; method_name: string | null;
	method_kind: string | null; amount_cents: number; installments: number; fee_cents: number; payer_name: string | null; voided_at: string | null; created_at: string;
};
export type Transaction = {
	id: string; direction: 'in' | 'out'; status: 'open' | 'settled' | 'cancelled'; description: string; category_id: string | null; category_name: string | null;
	account_id: string | null; method_id: string | null; method_name: string | null; gross_cents: number; fee_cents: number; net_cents: number;
	due_on: string; competence_on: string; settled_on: string | null; order_id: string | null; installment: number; installments: number; client_id: string | null; created_at: string;
};
export type CommissionEntry = {
	id: string; professional_id: string; professional_name: string; order_item_id: string | null; kind: 'service' | 'product' | 'package' | 'assistant' | 'tip' | 'bonus' | 'deduction';
	base_cents: number; rate_bp: number; amount_cents: number; status: string; detail: Record<string, unknown>;
};
export type OrderDetail = Order & {
	coupon_error: string | null;
	items: OrderItem[]; tips: { professional_id: string; professional_name: string; amount_cents: number }[]; payments: OrderPayment[];
	totals: Totals | null; wallet: Balances | null; transactions: Transaction[]; commissions: CommissionEntry[]; appointment_ids: string[];
	cashback: { enabled: boolean; limit_cents: number | null; min_order_cents: number; earned_cents: number };
};
export type PaymentMethod = {
	id: string; name: string; kind: 'cash' | 'pix' | 'debit' | 'credit' | 'voucher' | 'transfer' | 'exchange' | 'other';
	fees: [number, number][]; settle_days: number; max_installments: number; auto_settle: boolean; account_id: string | null; active: boolean; sort_order: number; version: number;
};
export type PublicReceipt = {
	salon: string; number: number; client_first_name: string | null; billed_at: string | null;
	items: { description: string; professional: string | null; qty_milli: number; gross_cents: number; net_cents: number }[];
	subtotal_cents: number; discount_cents: number; total_cents: number; tip_cents: number; change_cents: number; debt_cents: number; payments: [string, number][];
};

// ---- Financeiro e caixa ----
export type Account = {
	id: string; unit_id: string | null; name: string; kind: 'cash' | 'bank' | 'acquirer' | 'other'; opening_cents: number; active: boolean;
	balance_cents: number; forecast_cents: number; ledger_code: string; version: number;
};
export type DreGroup = 'revenue' | 'deduction' | 'cost' | 'expense' | 'other_in' | 'other_out' | 'none';
export type FinCategory = {
	id: string; direction: 'in' | 'out'; name: string; parent_id: string | null; system_key: string | null; active: boolean; uses: number;
	dre_group: DreGroup; fixed: boolean; ledger_code: string; version: number;
};
export type Entry = {
	id: string; kind: 'sale' | 'entry' | 'advance' | 'transfer' | 'supply' | 'bleed' | 'adjust'; direction: 'in' | 'out'; status: 'open' | 'settled' | 'cancelled';
	description: string; category_id: string | null; category_name: string | null; account_id: string | null; account_name: string | null;
	method_id: string | null; method_name: string | null; gross_cents: number; fee_cents: number; net_cents: number; due_on: string; competence_on: string;
	settled_on: string | null; order_id: string | null; order_number: number | null; installment: number; installments: number; client_id: string | null;
	client_name: string | null; professional_id: string | null; professional_name: string | null; counterparty: string; notes: string; document: string;
	recurrence_id: string | null; transfer_id: string | null; cash_session_id: string | null; checked_at: string | null; created_by_name: string | null;
	created_at: string; version: number;
};
export type FinSummary = {
	receivable_today_cents: number; payable_today_cents: number; overdue_receivable_cents: number; overdue_payable_cents: number; overdue_count: number;
	period_in_cents: number; period_out_cents: number; period_fees_cents: number;
};
export type FinOverview = { summary: FinSummary; accounts: Account[]; today: string };
export type FinSettings = {
	require_open_cash: boolean; backdate_days: number; lock_checked: boolean; multiple_cash: boolean; blind_close: boolean;
	pix_key: string | null; pix_provider: string; pix_simulated: boolean;
};
export type CloseRow = { key: string; label: string; expected_cents: number; counted_cents: number; diff_cents: number };
export type CashSession = {
	id: string; unit_id: string; account_id: string; account_name: string; operator_id: string; operator_name: string; status: 'open' | 'closed';
	opened_at: string; opening_cents: number; closed_at: string | null; closed_by_name: string | null; lines: CloseRow[]; diff_cents: number; notes: string;
	checked_at: string | null; checked_by_name: string | null; version: number;
};
export type CashFlow = { key: string; label: string; in_cents: number; out_cents: number; supplies_cents: number; bleeds_cents: number; count: number };
export type CashDetail = { session: CashSession; flows: CashFlow[]; expected_cash_cents: number | null; blind: boolean; entries: Entry[]; methods: PaymentMethod[] };
export type CashCurrent = { detail: CashDetail | null; require_open_cash: boolean };
export type PixCharge = {
	id: string; txid: string; order_id: string | null; method_id: string; amount_cents: number; status: 'pending' | 'paid' | 'expired' | 'used';
	payload: string; provider: string; expires_at: string; paid_at: string | null; end_to_end_id: string | null; payer_name: string | null; qr_svg: string;
};
export type CommissionRules = {
	basis: 'billing' | 'receipt'; deduct_card_fees: boolean; discount_reduces_base: boolean; deduct_additional_cost: boolean;
	deduct_products: boolean; courtesy_pays: boolean; admin_fee_bp: number; assistant_bp: number; assistant_from_professional: boolean;
};
export type CommissionOverrides = { [K in keyof CommissionRules]?: CommissionRules[K] | null };
export type CommissionStep = { label: string; cents: number };
export type CommissionLine = {
	id: string; professional_id: string; professional_name: string; order_id: string | null; order_number: number | null; client_name: string | null;
	order_item_id: string | null; kind: 'service' | 'product' | 'assistant' | 'tip' | 'bonus' | 'deduction'; base_cents: number; rate_bp: number;
	amount_cents: number; status: 'pending' | 'closed' | 'paid' | 'reversed'; competence_on: string; notes: string; closing_id: string | null;
	detail: { item?: string; service?: string; steps?: CommissionStep[]; tip?: boolean };
};
export type AdvanceRow = { id: string; professional_id: string; description: string; amount_cents: number; competence_on: string; closing_id: string | null };
export type CommissionSummaryRow = {
	professional_id: string; professional_name: string; commissions_cents: number; bonus_cents: number; deduction_cents: number; lines: number;
	advances_open_cents: number; advances_cents: number; total_cents: number;
	closed: { id: string; number: number; status: string; commissions_cents: number; bonus_cents: number; deduction_cents: number; advances_cents: number; total_cents: number } | null;
};
export type CommissionSummary = { from: string; to: string; rows: CommissionSummaryRow[] };
export type CommissionSimulation = {
	professional_id: string; professional_name: string; from: string; to: string; rules: CommissionRules; lines: CommissionLine[];
	advances: AdvanceRow[]; advances_taken: string[]; commissions_cents: number; bonus_cents: number; deduction_cents: number;
	advances_cents: number; advances_left_cents: number; total_cents: number;
};
export type CommissionClosing = {
	id: string; number: number; professional_id: string; professional_name: string; professional_phone: string | null; period_from: string;
	period_to: string; status: 'closed' | 'paid' | 'cancelled'; commissions_cents: number; bonus_cents: number; deduction_cents: number;
	advances_cents: number; total_cents: number; rules: CommissionRules; paid_on: string | null; account_id: string | null; account_name: string | null;
	transaction_id: string | null; cancel_reason: string | null; signed_at: string | null; signed_name: string | null; signed_ip: string | null;
	signature_svg: string | null; content_hash: string | null; created_at: string; version: number;
};
export type ClosingDetail = CommissionClosing & { lines: CommissionLine[]; advances: AdvanceRow[]; current_hash: string };
export type PublicClosing = {
	salon: string; number: number; professional_name: string; period_from: string; period_to: string; status: string; commissions_cents: number;
	bonus_cents: number; deduction_cents: number; advances_cents: number; total_cents: number;
	lines: { date: string; kind: string; description: string; amount_cents: number; steps: CommissionStep[] | null }[];
	advances: AdvanceRow[]; signed_at: string | null; signed_name: string | null; signature: string | null; content_hash: string;
};
export type StockPosition = {
	product_id: string; name: string; brand_name: string | null; measure: 'g' | 'ml' | 'un'; content_milli: number; cost_cents: number;
	sale_price_cents: number; min_stock_milli: number; sellable: boolean; for_use: boolean; barcode: string | null; qty_milli: number;
	value_cents: number; last_purchase_at: string | null; out_30d_milli: number;
};
export type StockMovement = {
	id: string; unit_id: string; unit_name: string; product_id: string; product_name: string; measure: string; qty_milli: number;
	reason: 'sale' | 'consumption' | 'purchase' | 'adjust' | 'reversal' | 'transfer' | 'loss' | 'internal_sale'; unit_cost_cents: number;
	order_id: string | null; order_number: number | null; purchase_id: string | null; purchase_number: number | null;
	professional_name: string | null; lot: string; expires_on: string | null; notes: string; created_by_name: string | null; created_at: string;
};
export type Supplier = {
	id: string; name: string; document: string | null; phone: string | null; email: string | null; contact: string; notes: string;
	active: boolean; purchases: number; version: number;
};
export type Purchase = {
	id: string; number: number; unit_id: string; unit_name: string; supplier_id: string | null; supplier_name: string | null; document: string;
	issued_on: string; status: 'draft' | 'received' | 'cancelled'; items_cents: number; freight_cents: number; other_cents: number;
	discount_cents: number; total_cents: number; update_cost: boolean; notes: string; item_count: number; open_cents: number; paid_cents: number;
	received_at: string | null; received_by_name: string | null; cancel_reason: string | null; created_by_name: string | null; created_at: string; version: number;
};
export type PurchaseItem = {
	id: string; product_id: string; product_name: string; measure: string; content_milli: number; qty_milli: number; unit_cost_cents: number;
	extras_cents: number; total_cents: number; lot: string; expires_on: string | null;
};
export type PurchaseDetail = Purchase & { items: PurchaseItem[]; payables: Entry[]; nfe_key?: string | null; nfe_dues?: { number: string; due_on: string | null; amount_cents: number }[] | null };

// ---- Pacotes ----
export type PackageTemplateItem = { service_id: string; service_name: string; list_price_cents: number; sessions: number };
export type PackageTemplate = {
	id: string; name: string; description: string; price_cents: number; validity_days: number; seller_commission_bp: number; active: boolean;
	list_cents: number; sold: number; version: number; items: PackageTemplateItem[];
};
export type PackageStatus = 'active' | 'exhausted' | 'expired' | 'cancelled';
export type ClientPackage = {
	id: string; client_id: string; client_name: string; template_id: string | null; name: string; price_cents: number; sold_on: string; expires_on: string;
	seller_id: string | null; seller_name: string | null; order_id: string | null; order_number: number | null; cancelled_at: string | null;
	cancel_reason: string | null; refund_cents: number; warned_at: string | null; sessions: number; used: number; version: number;
	status: PackageStatus; expiring: boolean;
};
export type PackageItem = { id: string; package_id: string; service_id: string; service_name: string; sessions: number; used: number; value_cents: number };
export type PackageMovement = {
	id: string; package_item_id: string; service_name: string; kind: 'sale' | 'use' | 'reversal' | 'adjust' | 'cancel'; sessions: number; value_cents: number;
	order_id: string | null; order_number: number | null; professional_name: string | null; notes: string; created_by_name: string | null; created_at: string;
};
export type PackageDetail = ClientPackage & { items: PackageItem[]; movements: PackageMovement[]; remaining_value_cents: number };
export type PackageAvailable = {
	package_id: string; package_item_id: string; package_name: string; service_id: string; service_name: string; remaining: number; sessions: number;
	expires_on: string; expired: boolean;
};

// ---- Marketing ----
export type PromotionTarget = { service_id: string | null; product_id: string | null; name: string };
export type Promotion = {
	id: string; name: string; code: string | null; discount_kind: 'percent' | 'fixed'; discount_bp: number; discount_cents: number;
	starts_on: string | null; ends_on: string | null; weekdays: number; applies_all: boolean; commission_full_price: boolean;
	max_uses: number | null; max_per_client: number | null; min_order_cents: number; active: boolean; uses: number;
	discount_given_cents: number; version: number; targets: PromotionTarget[];
};
export type Nps = { answers: number; promoters: number; passives: number; detractors: number; score: number; average_x10: number };
export type Review = {
	id: string; order_id: string; order_number: number; client_id: string | null; client_name: string | null; professional_id: string | null;
	professional_name: string | null; score: number; comment: string; allow_public: boolean; hidden: boolean; followup: 'none' | 'open' | 'done';
	followup_notes: string; followup_by_name: string | null; followup_at: string | null; created_at: string; version: number;
};
export type ReviewList = { reviews: Review[]; nps: Nps; by_professional: { professional_id: string; professional_name: string; nps: Nps }[]; open_followups: number };
export type Automation = {
	id: string; kind: string; enabled: boolean; template: string; offset_value: number; send_hour: number; sent_30d: number; updated_at: string; version: number;
	label: string; help: string; promotional: boolean; unit: 'hours_before' | 'hours_after' | 'days_before' | 'days_after' | 'days_without' | 'every_days' | 'none';
	offset_min: number; offset_max: number; uses_send_hour: boolean; fields: string[]; default_template: string; preview: string;
};
export type AutomationList = { automations: Automation[]; simulated: boolean };
export type OutMessage = {
	id: string; channel: 'whatsapp' | 'sms' | 'email'; recipient: string; client_id: string | null; client_name: string | null; kind: string; body: string;
	status: 'queued' | 'sent' | 'delivered' | 'read' | 'failed' | 'simulated'; error: string | null; attempts: number; resent_from: string | null; resent_at: string | null;
	sent_at: string | null; delivered_at: string | null; read_at: string | null; failed_at: string | null; created_at: string;
};
export type MessageHealth = { total: number; queued: number; sent: number; delivered: number; read: number; failed: number; simulated: number; delivery_bp: number; failure_bp: number };
export type MessageCenter = { health: MessageHealth; failures_by_kind: { kind: string; n: number }[]; items: OutMessage[]; sms_fallback: boolean; simulated: boolean };
// Página do salão e reserva online (MK-01/02/03).
export type PublicPageCfg = { enabled: boolean; about: string; amenities: string[]; instagram: string; whatsapp: string; photos: string[]; show_reviews: boolean };
export type BookingCfg = { enabled: boolean; flow: 'service_first' | 'professional_first'; max_services: number; deposit_bp: number; pay_local: boolean; pay_pix: boolean; pay_card: boolean; hold_min: number };
export type PageSettings = {
	page: PublicPageCfg; booking: BookingCfg; online_min_notice_min: number; online_max_days: number; online_cancel_hours: number;
	url: string; slug: string; photos: FileRow[]; amenity_suggestions: string[];
	pix_ready: boolean; card_ready: boolean; pix_simulated: boolean; card_simulated: boolean; online_services: number; online_professionals: number;
};
export type PayKind = 'local' | 'pix' | 'card';
export type PublicService = { id: string; name: string; description: string; category: string | null; price_type: 'fixed' | 'from' | 'on_request'; price_cents: number; duration_min: number };
export type PublicPro = { id: string; display_name: string; bio: string; color: string; service_ids: string[] };
export type PublicReview = { score: number; comment: string; first_name: string; professional: string | null; created_at: string };
export type SalonPage = {
	salon: { name: string; slug: string; phone: string | null; email: string | null; address: Record<string, string> };
	about: string; amenities: string[]; instagram: string; whatsapp: string; photos: string[];
	hours: { weekday: number; label: string; open: string | null; close: string | null }[];
	services: PublicService[]; professionals: PublicPro[]; reviews: PublicReview[]; rating_count: number; rating_avg_x10: number;
	booking: { enabled: boolean; flow: 'service_first' | 'professional_first'; max_services: number; deposit_bp: number; options: PayKind[]; min_notice_min: number; max_days: number; cancel_hours: number; today: string };
};
export type SlotPro = { professional_id: string; display_name: string; duration_min: number; price_cents: number; starts: number[] };
export type PaymentView = { method: 'pix' | 'card'; amount_cents: number; status: 'pending' | 'paid' | 'expired'; expires_at: string; pix_payload: string | null; qr_svg: string | null; checkout_url: string | null; simulated: boolean };
// Painel e relatórios (RL-01 a RL-04).
export type RPeriod = { from: string; to: string; today: string };
export type Kpi = { value: number; previous: number; delta_bp: number | null };
export type RCount = { key: string; count: number };
export type DayValue = { day: string; cents: number; count: number };
export type Ranked = { id: string | null; name: string; cents: number; count: number };
export type Dashboard = {
	period: RPeriod; previous: RPeriod; sales: Kpi; clients: Kpi; orders: Kpi; ticket: Kpi;
	services_cents: number; products_cents: number; order_counts: { open: number; billed: number; cancelled: number };
	appointments: RCount[]; daily: DayValue[]; top_services: Ranked[]; top_products: Ranked[]; top_professionals: Ranked[]; own_only: boolean;
};
export type MoneyLine = { name: string; gross_cents: number; fee_cents: number; net_cents: number; count: number };
export type CashRow = { id: string; account: string; operator: string; status: 'open' | 'closed'; opened_at: string; closed_at: string | null; opening_cents: number; expected_cents: number; diff_cents: number; checked: boolean };
export type FinanceReport = { period: RPeriod; receipts: MoneyLine[]; expenses: MoneyLine[]; daily: { day: string; in_cents: number; out_cents: number }[]; cash: CashRow[]; in_cents: number; out_cents: number; fees_cents: number };
export type ApptRow = { id: string; day: string; start_min: number; client_name: string | null; services: string; professionals: string; status: ApptStatus; origin: string; created_by: string | null; created_at: string; cancel_reason: string | null; deleted_at: string | null; price_cents: number };
export type Occupancy = { professional_id: string; display_name: string; color: string; available_min: number; busy_min: number; occupancy_bp: number; appointments: number };
export type ApptReport = { period: RPeriod; rows: ApptRow[]; by_status: RCount[]; by_origin: RCount[]; occupancy: Occupancy[]; creators: { id: string; name: string }[]; truncated: boolean };
export type ClientReportRow = { id: string; full_name: string; phone: string | null; birthday: string | null; last_visit: string | null; first_visit: string | null; visits: number; spent_cents: number; debt_cents: number; marketing: boolean };
export type ClientsReport = {
	kind: string; period: RPeriod; month: number; days: number; rows: ClientReportRow[]; total_cents: number;
	returning: { served: number; new_clients: number; returning: number; previous_new: number; previous_came_back: number; return_bp: number } | null;
};

// ---- Estoque V1.5: validades, pedidos, inventário e NF-e ----
export type StockLot = {
	unit_id: string; unit_name: string; product_id: string; product_name: string; measure: string; lot: string;
	expires_on: string | null; qty_milli: number; value_cents: number; state: 'expired' | 'soon' | 'ok' | null; days: number | null;
};
export type ProductRequest = {
	id: string; number: number; unit_id: string; professional_id: string; professional_name: string; product_id: string; product_name: string;
	measure: string; qty_milli: number; stock_milli: number; notes: string; status: 'open' | 'picked' | 'done' | 'cancelled';
	requested_by: string | null; requested_by_name: string | null; picked_by_name: string | null; picked_at: string | null;
	done_by_name: string | null; done_at: string | null; cancel_reason: string | null; created_at: string;
};
export type InventoryCount = {
	id: string; number: number; unit_id: string; unit_name: string; status: 'open' | 'closed' | 'cancelled'; notes: string;
	started_by_name: string | null; closed_by_name: string | null; closed_at: string | null; counted: number; differences: number;
	difference_cents: number; created_at: string;
};
export type CountLine = {
	product_id: string; name: string; brand_name: string | null; barcode: string | null; measure: string; content_milli: number; cost_cents: number;
	stock_milli: number; expected_milli: number | null; counted_milli: number | null; reason: string | null; reason_notes: string | null;
	counted_by_name: string | null; counted_at: string | null;
};
export type InventoryDetail = InventoryCount & { lines: CountLine[]; reasons: { value: string; label: string }[] };
export type NfeItem = {
	index: number; code: string; ean: string | null; name: string; ncm: string; unit: string; qty_milli: number; unit_price_cents: number;
	total_cents: number; discount_cents: number; lots: { lot: string; expires_on: string | null; qty_milli: number }[];
};
export type NfePreview = {
	nfe: {
		key: string; number: string; series: string; issued_on: string | null; supplier_document: string; supplier_name: string; supplier_trade_name: string;
		items: NfeItem[]; items_cents: number; freight_cents: number; other_cents: number; discount_cents: number; total_cents: number;
		dues: { number: string; due_on: string | null; amount_cents: number }[];
	};
	supplier_id: string | null; supplier_name: string | null; duplicate_purchase: number | null;
	lines: (NfeItem & { product_id: string | null; matched_by: 'code' | 'barcode' | null; factor_milli: number })[];
};

// ---- Financeiro V1.5: conciliação, DRE, fluxo, contador e notas fiscais ----
export type StatementImport = {
	id: string; account_id: string; account_name: string; kind: 'bank' | 'acquirer'; format: 'ofx' | 'csv'; file_name: string;
	first_on: string | null; last_on: string | null; lines: number; pending: number; matched: number; created_by_name: string | null; created_at: string;
};
export type StatementLine = {
	id: string; import_id: string; account_id: string; kind: 'bank' | 'acquirer'; posted_on: string; amount_cents: number; description: string; reference: string;
	gross_cents: number | null; fee_cents: number | null; brand: string; installment: number | null; installments: number | null;
	status: 'pending' | 'matched' | 'ignored' | 'created'; transaction_id: string | null; expected_fee_cents: number | null;
	tx_description: string | null; tx_direction: string | null; tx_gross_cents: number | null; tx_net_cents: number | null; tx_due_on: string | null;
	tx_order_number: number | null; matched_by_name: string | null; version: number;
};
export type OpenItem = {
	id: string; direction: 'in' | 'out'; status: string; description: string; gross_cents: number; fee_cents: number; net_cents: number;
	installment: number; installments: number; due_on: string; settled_on: string | null; method_kind: string | null; method_name: string | null; order_number: number | null;
};
export type StatementDetail = { import: StatementImport; lines: StatementLine[]; open: OpenItem[] };
export type ImportResult = { import: StatementImport; duplicates: number; matched: number };
export type FeeDivergence = {
	line_id: string; account_name: string; posted_on: string; brand: string; installment: number | null; installments: number | null; method_name: string | null;
	gross_cents: number; fee_cents: number; expected_fee_cents: number; diff_cents: number; order_number: number | null; reference: string;
};
export type DivReport = { rows: FeeDivergence[]; diff_cents: number };
export type Dre = {
	revenue_cents: number; deductions_cents: number; net_revenue_cents: number; costs_cents: number; gross_profit_cents: number;
	fixed_expenses_cents: number; variable_expenses_cents: number; operating_cents: number; other_in_cents: number; other_out_cents: number;
	result_cents: number; contribution_bp: number | null; breakeven_cents: number | null; margin_bp: number | null;
};
export type DreLine = { category_id: string; name: string; direction: 'in' | 'out'; dre_group: DreGroup; fixed: boolean; cents: number };
export type DreReport = {
	from: string; to: string; dre: Dre; previous: Dre; previous_from: string; previous_to: string; card_fees_cents: number;
	commissions_cents: number; cogs_cents: number; lines: DreLine[];
};
export type FlowPoint = { day: string; in_cents: number; out_cents: number; planned_in_cents: number; planned_out_cents: number; balance_cents: number; projected: boolean };
export type CashFlowReport = {
	from: string; to: string; today: string; opening_cents: number; late_in_cents: number; late_out_cents: number; closing_cents: number;
	lowest_cents: number; lowest_on: string; days: FlowPoint[];
};
export type AccountingRow = {
	id: string; settled_on: string; competence_on: string; direction: 'in' | 'out'; kind: string; description: string; document: string; counterparty: string;
	gross_cents: number; fee_cents: number; net_cents: number; account_name: string | null; account_code: string | null; category_name: string | null;
	category_code: string | null; method_name: string | null; order_number: number | null;
};
export type LedgerExport = { rows: AccountingRow[]; missing_codes: string[] };
export type FiscalSettings = {
	cnpj: string; im: string; ie: string; regime: 'simples' | 'mei' | 'presumido' | 'real'; iss_bp: number; service_code: string; city_code: string;
	nfse_series: string; nfce_series: string; csc_id: string; csc: string; auto_issue: boolean; environment: 'homologation' | 'production';
};
export type FiscalView = { settings: FiscalSettings; has_csc: boolean; missing_nfse: string[]; missing_nfce: string[]; provider: string; simulated: boolean };
export type FiscalDoc = {
	id: string; kind: 'nfse' | 'nfce' | 'nfe'; order_id: string | null; order_number: number | null; series: string; number: number | null;
	status: 'processing' | 'authorized' | 'rejected' | 'cancelled'; amount_cents: number; tax_cents: number; payload: Record<string, unknown>;
	access_key: string | null; protocol: string | null; verify_code: string | null; error: string | null; cancel_reason: string | null;
	reissue_of: string | null; environment: string; attempts: number; created_by_name: string | null; issued_at: string | null; cancelled_at: string | null; created_at: string;
};

// ---- Comissões V1.5: metas (CO-08) e contrato de parceria (CO-09) ----
export type GoalMetric = 'revenue' | 'services' | 'products' | 'ticket';
export type Goal = {
	id: string; professional_id: string; professional_name: string; professional_color: string; metric: GoalMetric; month: string;
	target: number; bonus_cents: number; bonus_entry_id: string | null; reached_at: string | null; notes: string; version: number;
};
export type GoalView = Goal & {
	metric_label: string; is_money: boolean; value: number; progress_bp: number; reached: boolean;
	pace: { projected: number; on_track: boolean; per_day: number; days_left: number };
};
export type GoalsReport = { month: string; today: string; goals: GoalView[] };
export type ContractData = {
	salon_name: string; salon_document: string; salon_address: string; city: string; professional_name: string; professional_document: string;
	professional_address: string; activities: string; salon_share_bp: number; payment_day: number; starts_on: string | null; ends_on: string | null;
	notice_days: number; extra_clauses: string;
};
export type ContractState = 'draft' | 'sent' | 'scheduled' | 'active' | 'expiring' | 'expired' | 'terminated';
export type PartnerContract = {
	id: string; number: number; professional_id: string; professional_name: string; professional_phone: string | null; status: 'draft' | 'sent' | 'signed' | 'terminated';
	state: ContractState; data: ContractData; starts_on: string; ends_on: string | null; salon_share_bp: number; body: string | null; body_hash: string | null;
	sent_at: string | null; sent_by_name: string | null; signed_at: string | null; signer_name: string | null; signature_svg: string | null; ip: string | null;
	terminated_at: string | null; terminated_on: string | null; termination_reason: string | null; renewed_from: string | null; renewed_by: string | null;
	created_by_name: string | null; created_at: string; version: number;
};
export type ContractDetail = { contract: PartnerContract; body: string; problem: { field: string; message: string } | null };
export type PublicContract = {
	salon: string; number: number; professional_name: string; status: string; body: string; body_hash: string;
	signed_at: string | null; signer_name: string | null; signature: string | null;
};

// ---- Anamneses e documentos (AN-01 a AN-03) ----
export type FieldKind = 'section' | 'text' | 'long_text' | 'yes_no' | 'choice' | 'date';
export type FormField = {
	id: string; kind: FieldKind; label: string; help: string; required: boolean; options: string[];
	multiple: boolean; detail_on_yes: boolean; alert: boolean;
};
export type FormTemplate = {
	id: string; kind: 'anamnesis' | 'document'; name: string; description: string; fields: FormField[]; body: string;
	active: boolean; uses: number; updated_at: string; version: number;
};
export type FormVariable = { key: string; label: string };
export type FormAnswer = { text?: string | null; yes?: boolean | null; detail?: string | null; choices?: string[]; date?: string | null };
export type ClientForm = {
	id: string; client_id: string; client_name: string; template_id: string; kind: 'anamnesis' | 'document'; title: string;
	fields: FormField[]; alert_count: number; content_hash: string | null; appointment_id: string | null;
	status: 'pending' | 'signed' | 'cancelled'; sent_at: string | null; sent_by_name: string | null; signer_name: string | null;
	signature_svg: string | null; ip: string | null; signed_at: string | null; cancelled_at: string | null; cancel_reason: string | null;
	erased_at: string | null; created_by_name: string | null; created_at: string; version: number;
};
export type ClientFormItem = ClientForm & { alerts: string[] };
export type ApptSummary = { id: string; client_id: string | null; services: string; professionals: string; total_cents: number; starts_at: string };
export type ClientForms = { forms: ClientFormItem[]; alerts: string[]; appointments: ApptSummary[] };
export type QaLine = { id: string; kind: FieldKind; label: string; help: string; answer: string; alert: boolean };
export type ClientFormDetail = { form: ClientForm; lines: QaLine[]; body: string | null; alerts: string[] };
export type FormLink = { form: ClientForm; url: string; queued: boolean; missing: string[] };
export type PublicClientForm = {
	salon: string; title: string; kind: 'anamnesis' | 'document'; client_name: string; status: string; fields: FormField[];
	body: string | null; lines: QaLine[]; signer_name: string | null; signature: string | null; signed_at: string | null;
	content_hash: string | null;
};

// ---- Caixa de entrada do WhatsApp (MK-07) ----
export type Conversation = {
	id: string; phone: string; contact_name: string; client_id: string | null; client_name: string | null;
	status: 'open' | 'closed'; assigned_to: string | null; assigned_name: string | null; unread: number;
	last_inbound_at: string | null; last_message_at: string; last_preview: string; version: number;
};
export type InboxList = {
	items: Conversation[]; unread: number; simulated: boolean; phone_number_id: string | null;
	can_reply: boolean; can_view_all: boolean; can_manage: boolean; agents: { id: string; name: string }[];
};
export type ThreadMessage = {
	id: string; direction: 'in' | 'out'; kind: string; body: string; status: string | null;
	author_name: string | null; error: string | null; at: string;
};
export type QuickRendered = { id: string; shortcut: string; title: string; text: string };
export type ConversationDetail = {
	conversation: Conversation; messages: ThreadMessage[]; window_left_secs: number; quick_replies: QuickRendered[];
	assistant: AssistantPause | null;
};
// ---- Retrospectiva anual (RL-08) ----
export type RetroCard = { key: string; title: string; value: string; caption: string; items: string[] };
export type RetroView = { year: number; years: number[]; partial: boolean; salon: string; accent_color: string; cards: RetroCard[]; by_month: number[]; can_share: boolean };
// ---- Google e Instagram (MK-13) ----
export type ListingChannel = {
	channel: 'google_booking' | 'google_profile' | 'instagram'; label: string; enabled: boolean;
	status: 'off' | 'pending' | 'live' | 'error'; error: string | null; synced_at: string | null; link: string; missing: string[];
};
export type ListingCheck = { key: string; ok: boolean; label: string; fix: string; needed_by: string[] };
export type ListingView = {
	channels: ListingChannel[]; checks: ListingCheck[]; origins: { origin: string; appointments: number; cancelled: number }[];
	provider: string; simulated: boolean; booking_server: boolean; merchant_id: string; can_edit: boolean;
};
export type FeedPreview = { merchant: Record<string, unknown>; services: Record<string, unknown>[]; availability: Record<string, unknown>[] };
// ---- Assistente de agendamento no WhatsApp (MK-12) ----
export type AssistantPause = { paused: boolean; reason: string | null };
export type AssistantSettings = { enabled: boolean; name: string; can_book: boolean; can_reschedule: boolean; can_cancel: boolean };
export type AssistantView = {
	settings: AssistantSettings; provider: string; whatsapp_connected: boolean; simulated_messenger: boolean;
	booking_enabled: boolean; can_edit: boolean;
	stats: { conversations: number; booked: number; rescheduled: number; cancelled: number; handoffs: number };
};
export type QuickReply = { id: string; shortcut: string; title: string; body: string; active: boolean; version: number };
export type QuickList = { items: QuickReply[]; variables: [string, string][] };

// ---- Cashback por item (MK-10) ----
export type CashbackSettings = { enabled: boolean; default_bp: number; validity_days: number; max_use_bp: number; min_order_cents: number };
export type CashbackItem = { kind: 'service' | 'product'; id: string; name: string; category: string | null; price_cents: number; cashback_bp: number | null };
export type CashbackView = {
	settings: CashbackSettings; can_edit: boolean; items: CashbackItem[];
	summary: { outstanding_cents: number; clients_with_balance: number; expiring_30d_cents: number; earned_month_cents: number; used_month_cents: number };
};
// ---- Relatórios V1.5 (RL-05 a RL-07) ----
export type ProRow = { professional_id: string; display_name: string; color: string; services: number; services_cents: number; products: number; products_cents: number; orders: number; clients: number; returning_clients: number; new_clients: number; commission_cents: number; ticket_cents: number; loyalty_bp: number; available_min: number; busy_min: number; occupancy_bp: number };
export type ProReport = { period: RPeriod; rows: ProRow[]; own_only: boolean };
export type Slice = { key: string; cents: number; count: number };
export type TopClient = { client_id: string; name: string; cents: number; orders: number };
export type SalesReport = { period: RPeriod; by_category: Slice[]; by_method: Slice[]; by_weekday: { weekday: number; cents: number; orders: number }[]; heat: number[][]; top_services: Ranked[]; top_products: Ranked[]; top_professionals: Ranked[]; top_clients: TopClient[] };
export type StockNow = { value_cents: number; products: number; below_min: number; lots_expiring_30d: number; lots_expired: number };
export type StockReport = { period: RPeriod; now: StockNow; moves: Slice[]; top_outflow: Slice[] };
export type MessageKindRow = { kind: string; total: number; delivered: number; read: number; failed: number; simulated: number };
export type MessagesReport = { period: RPeriod; by_kind: MessageKindRow[]; inbox: { conversations: number; received: number; replies: number; avg_response_min: number | null } };
export type ReportFavorite = { id: string; report: string; name: string; params: { preset?: string; from?: string; to?: string }; created_at: string };
export type ReportSchedule = { id: string; user_id: string; user_name: string; report: string; name: string; period: string; frequency: 'weekly' | 'monthly'; day: number; hour: number; recipients: string[]; active: boolean; next_run_at: string; last_sent_at: string | null; version: number };
export type ScheduleList = { items: ReportSchedule[]; reports: [string, string][]; periods: [string, string][] };
// ---- Suporte com IA (PL-06) ----
export type SupportLink = { label: string; href: string };
export type SupportMessage = { id: string; author: 'user' | 'assistant' | 'staff' | 'system'; staff_name: string | null; body: string; links: SupportLink[]; created_at: string };
export type SupportConversation = { id: string; tenant_id: string; user_id: string; status: 'bot' | 'waiting' | 'staff' | 'closed'; page: string; context: Record<string, unknown>; handed_off_at: string | null; staff_id: string | null; closed_at: string | null; last_message_at: string; unread_user: boolean; created_at: string };
export type SupportView = { conversation: SupportConversation | null; messages: SupportMessage[]; greeting: string; simulated: boolean; hours: string };

// Assinaturas recorrentes de clientes (PC-04).
export type PlanItem = { service_id: string; qty: number };
export type MembershipPlan = {
	id: string; name: string; description: string; price_cents: number; items: PlanItem[]; service_discount_bp: number; product_discount_bp: number;
	active: boolean; members: number; version: number;
};
export type MembershipStatus = 'pending' | 'active' | 'past_due' | 'cancelled';
export type Membership = {
	id: string; client_id: string; client_name: string; client_phone: string | null; plan_id: string; name: string; price_cents: number; items: PlanItem[];
	service_discount_bp: number; product_discount_bp: number; status: MembershipStatus; method: 'pix' | 'card'; card_last4: string | null; anchor_day: number;
	period_from: string | null; period_to: string | null; cancel_at_period_end: boolean; cancelled_at: string | null; cancel_reason: string | null; created_at: string; version: number;
};
export type MembershipInvoice = {
	id: string; membership_id: string; period_from: string; period_to: string; amount_cents: number; method: 'pix' | 'card'; status: 'pending' | 'paid' | 'void';
	attempts: number; next_attempt_at: string | null; last_error: string | null; pix_charge_id: string | null; paid_at: string | null; created_at: string;
};
export type MembershipUsage = { service_id: string; service_name: string; included: number; used: number };
export type MembershipView = Membership & { usage: MembershipUsage[]; open_invoice: MembershipInvoice | null };
export type MembershipDetail = MembershipView & { invoices: MembershipInvoice[] };
export type MembershipList = {
	items: Membership[]; numbers: { active: number; past_due: number; mrr_cents: number; paid_month_cents: number }; plans: MembershipPlan[];
	pix_ready: boolean; card_simulated: boolean;
};

// Repasse de comissões por Pix (CO-07)
export type PixKeyType = 'cpf' | 'cnpj' | 'email' | 'phone' | 'random';
export type PixKeyView = { key_type: PixKeyType; key_type_label: string; masked: string; key: string | null; holder_name: string; updated_at: string };
export type PayoutPreviewItem = {
	closing_id: string; number: number; professional_id: string; professional_name: string; amount_cents: number;
	key: PixKeyView | null; key_recent: boolean; blocked: string | null;
};
export type PayoutPreview = { items: PayoutPreviewItem[]; total_cents: number; provider: string; simulated: boolean };
export type Payout = {
	id: string; batch_id: string; batch_number: number; account_id: string; closing_id: string; closing_number: number;
	professional_id: string; professional_name: string; key_type: PixKeyType; key: string; amount_cents: number;
	status: 'pending' | 'sent' | 'failed'; provider_id: string | null; end_to_end_id: string | null; error: string | null;
	attempts: number; sent_at: string | null; created_at: string;
};
export type PayoutBatch = {
	id: string; number: number; account_id: string; account_name: string; total_cents: number; items: number;
	sent: number; pending: number; failed: number; sent_cents: number; created_by_name: string | null; created_at: string;
};
export type PayoutBatchList = { items: PayoutBatch[]; provider: string; simulated: boolean };

// Ranking da equipe (CO-10)
export type RankMetric = 'occupancy' | 'ticket' | 'retention' | 'rating';
export type RankRow = {
	professional_id: string; display_name: string; color: string; position: number | null; movement: number | null; score: number;
	leads: RankMetric[]; orders: number | null; occupancy_bp: number | null; ticket_cents: number | null; retention_bp: number | null;
	rating_x100: number | null; reviews: number | null; missing_orders: number; me: boolean;
};
export type RankSettings = { weights: Record<RankMetric, number>; min_orders: number; min_reviews: number; show_team: boolean };
export type RankingView = { period: { from: string; to: string; today: string }; rows: RankRow[]; settings: RankSettings; full: boolean; can_configure: boolean };
export type RestockStatus = 'critical' | 'soon' | 'ok';
export type RestockSettings = { lookback_days: number; lead_days: number; cover_days: number; tolerance_bp: number; min_services: number };
export type RestockRow = {
	product_id: string; name: string; measure: string; content_milli: number; balance_milli: number; min_stock_milli: number;
	incoming_milli: number; daily_milli: number; days_left: number | null; runs_out_on: string | null; packages_milli: number;
	cost_cents: number; total_cents: number; status: RestockStatus; supplier_id: string | null; supplier_name: string | null; reason: string;
};
export type RestockView = { rows: RestockRow[]; settings: RestockSettings; total_cents: number; can_order: boolean; can_configure: boolean };
export type CreatedPurchase = { id: string; number: number; supplier_name: string | null; items: number; total_cents: number };
export type UsageRow = {
	professional_id: string; professional_name: string; product_id: string; product_name: string; measure: string; qty_milli: number;
	services: number; rate_milli: number | null; team_rate_milli: number | null; over_bp: number | null; excess_milli: number;
	excess_cost_cents: number; flagged: boolean;
};
export type ConsumptionView = { period: { from: string; to: string; today: string }; rows: UsageRow[]; flagged: number; excess_cost_cents: number; settings: RestockSettings };
export type LoyaltyTier = { name: string; min_points: number; bonus_bp: number };
export type LoyaltySettings = { enabled: boolean; points_per_real: number; validity_days: number; tiers: LoyaltyTier[]; referral_enabled: boolean; referrer_points: number; referred_points: number };
export type LoyaltyReward = { id: string; name: string; points: number; credit_cents: number; active: boolean; redeemed: number; version: number };
export type Referral = {
	id: string; referrer_id: string; referrer_name: string; referred_id: string; referred_name: string; origin: 'link' | 'manual';
	status: 'pending' | 'rewarded' | 'cancelled'; referrer_points: number; referred_points: number; order_id: string | null; rewarded_at: string | null; created_at: string;
};
export type LoyaltyProgram = {
	settings: LoyaltySettings; rewards: LoyaltyReward[]; referrals: Referral[]; can_edit: boolean;
	overview: { members: number; earned_30d: number; redeemed_30d: number; referrals_pending: number; referrals_rewarded: number };
};
export type PointRow = { id: string; kind: 'earn' | 'redeem' | 'referral' | 'adjust' | 'reversal'; points: number; expires_on: string | null; reason: string; order_id: string | null; order_number: number | null; reward_name: string | null; created_at: string };
export type ClientLoyalty = {
	enabled: boolean; balance: number; expiring: number; expiring_on: string | null; earned_12m: number;
	tier: { name: string; bonus_bp: number }; next_tier: { name: string; bonus_bp: number } | null; next_missing: number | null;
	history: PointRow[]; rewards: LoyaltyReward[]; referral_enabled: boolean; referral_code: string | null; referral_path: string | null; referral_url: string | null;
	referrals: Referral[]; referrer_points: number; referred_points: number; can_redeem: boolean; can_adjust: boolean;
};
