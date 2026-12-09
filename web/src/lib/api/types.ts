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

export type Unit = { id: string; name: string; timezone: string | null };

export type Me = {
	user: User; tenant: Company; professional_id: string | null; is_owner: boolean;
	permissions: Matrix; unread_notifications: number; units: Unit[];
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
	id: string; actor_id: string | null; actor_name: string | null; action: string; entity_type: string;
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
	last_sheet: Sheet | null; pinned_notes: Note[]; consents: ConsentState[];
};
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
export type ServiceDetail = Service & { public_price: string; professionals: ServicePro[]; products: ServiceProduct[]; resource_ids: string[]; margin: Margin | null };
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
export type AgendaView = { items: AgendaItem[]; blocks: AgendaBlock[]; professionals: AgendaPro[]; settings: AgendaSettings; today: string; now_min: number };
export type Appointment = {
	id: string; client_id: string | null; status: ApptStatus; origin: string; notes: string; recurrence_id: string | null; order_id: string | null;
	cancel_reason: string | null; created_by: string | null; created_by_name: string | null; created_at: string; version: number;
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
