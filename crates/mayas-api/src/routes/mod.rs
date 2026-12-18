pub mod agenda;
pub mod audit;
pub mod auth;
pub mod automations;
pub mod backoffice;
pub mod booking;
pub mod cash;
pub mod cashback;
pub mod catalog;
pub mod clients;
pub mod commissions;
pub mod concierge;
pub mod devices;
pub mod finance;
pub mod finance_reports;
pub mod fiscal;
pub mod forms;
pub mod gallery;
pub mod goals;
pub mod health;
pub mod inbox;
pub mod integrations;
pub mod listing;
pub mod loyalty;
pub mod me;
pub mod memberships;
pub mod mobile;
pub mod noshow;
pub mod orders;
pub mod packages;
pub mod partners;
pub mod payouts;
pub mod promotions;
pub mod ranking;
pub mod reception;
pub mod reconcile;
pub mod reports;
pub mod reports_v15;
pub mod restock;
pub mod retro;
pub mod reviews;
pub mod seed;
pub mod settings;
pub mod status;
pub mod stock;
pub mod stock_ops;
pub mod subscription;
pub mod support;
pub mod sync;
pub mod team;
pub mod units;

use axum::Router;
use axum::routing::{delete, get, post, put};

use crate::{ApiDoc, AppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/health", get(health::health))
        .route("/openapi.json", get(openapi))
        // Autenticação
        .route("/auth/signup", post(auth::signup))
        .route("/auth/login", post(auth::login))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/me", get(auth::me))
        .route("/auth/slug-available", get(auth::slug_available))
        .route("/auth/password", post(auth::change_password))
        .route("/auth/sessions", get(auth::list_sessions))
        .route("/auth/sessions/{id}", delete(auth::revoke_session))
        // Eu
        .route("/me/preferences", put(me::put_preferences))
        .route("/me/nps", get(me::get_nps).post(me::post_nps))
        .route("/support", get(support::get))
        .route("/support/messages", post(support::send))
        .route("/support/handoff", post(support::handoff))
        .route("/support/close", post(support::close))
        .route(
            "/me/notification-prefs",
            get(me::get_notification_prefs).put(me::put_notification_prefs),
        )
        .route("/sync/push", post(sync::push))
        .route("/sync/ops", get(sync::list))
        .route("/me/push-devices", get(mobile::list).post(mobile::register))
        .route("/me/push-devices/{id}", delete(mobile::revoke))
        .route("/me/notifications", get(me::list_notifications))
        .route(
            "/me/notifications/read-all",
            post(me::read_all_notifications),
        )
        .route("/me/notifications/{id}/read", post(me::read_notification))
        // Configurações
        .route(
            "/settings/company",
            get(settings::get_company).put(settings::put_company),
        )
        .route("/settings/permissions", get(settings::permission_catalog))
        .route(
            "/settings/profiles",
            get(settings::list_profiles).post(settings::create_profile),
        )
        .route(
            "/settings/profiles/{id}",
            put(settings::update_profile).delete(settings::delete_profile),
        )
        // Equipe
        .route("/team/users", get(team::list_users).post(team::create_user))
        .route("/team/users/{id}", put(team::update_user))
        .route("/team/users/{id}/password", post(team::reset_password))
        .route(
            "/team/professionals",
            get(team::list_professionals).post(team::create_professional),
        )
        .route(
            "/team/professionals/{id}",
            get(team::get_professional)
                .put(team::update_professional)
                .delete(team::delete_professional),
        )
        // Clientes
        .route("/clients", get(clients::list).post(clients::create))
        .route("/clients/tags", get(clients::tags))
        .route("/clients/bulk-tag", post(clients::bulk_tag))
        .route("/clients/duplicates", get(clients::duplicates))
        .route("/clients/import", post(clients::import))
        .route(
            "/clients/segments",
            get(gallery::segments).post(gallery::recompute),
        )
        .route("/clients/{id}/gallery", get(gallery::gallery))
        .route("/clients/{id}/gallery/{file}", put(gallery::set_photo))
        .route("/clients/{id}/image-term", delete(gallery::revoke))
        .route("/clients/{id}/image-term/link", post(gallery::term_link))
        .route(
            "/clients/{id}",
            get(clients::get)
                .put(clients::update)
                .delete(clients::delete),
        )
        .route("/clients/{id}/merge", post(clients::merge))
        .route("/clients/{id}/export", get(clients::export))
        .route("/clients/{id}/anonymize", post(clients::anonymize))
        .route(
            "/clients/{id}/consents",
            get(clients::consents).post(clients::record_consent),
        )
        .route(
            "/clients/{id}/notes",
            get(clients::notes).post(clients::add_note),
        )
        .route("/clients/{id}/notes/{note}", delete(clients::delete_note))
        .route(
            "/clients/{id}/sheets",
            get(clients::sheets).post(clients::add_sheet),
        )
        .route("/clients/{id}/sheets/{sheet}", put(clients::update_sheet))
        .route(
            "/clients/{id}/ledger",
            get(clients::ledger).post(clients::adjust_ledger),
        )
        .route(
            "/clients/{id}/files",
            get(clients::files)
                .post(clients::upload)
                .layer(axum::extract::DefaultBodyLimit::max(
                    crate::storage::MAX_UPLOAD + 64 * 1024,
                )),
        )
        .route(
            "/files/{id}",
            get(clients::download).delete(clients::delete_file),
        )
        // Catálogo
        .route(
            "/catalog/categories",
            get(catalog::list_categories).post(catalog::create_category),
        )
        .route(
            "/catalog/categories/{id}",
            put(catalog::update_category).delete(catalog::delete_category),
        )
        .route(
            "/catalog/brands",
            get(catalog::list_brands).post(catalog::create_brand),
        )
        .route("/catalog/brands/{id}", delete(catalog::delete_brand))
        .route(
            "/catalog/resources",
            get(catalog::list_resources).post(catalog::create_resource),
        )
        .route(
            "/catalog/resources/{id}",
            put(catalog::update_resource).delete(catalog::delete_resource),
        )
        .route(
            "/catalog/services",
            get(catalog::list_services).post(catalog::create_service),
        )
        .route("/catalog/services/bulk", post(catalog::bulk_services))
        .route(
            "/catalog/services/{id}",
            get(catalog::get_service)
                .put(catalog::update_service)
                .delete(catalog::delete_service),
        )
        .route(
            "/catalog/services/{id}/photo",
            post(catalog::service_photo).layer(axum::extract::DefaultBodyLimit::max(
                crate::storage::MAX_UPLOAD + 64 * 1024,
            )),
        )
        .route(
            "/catalog/products",
            get(catalog::list_products).post(catalog::create_product),
        )
        .route("/catalog/products/bulk", post(catalog::bulk_products))
        .route(
            "/catalog/products/{id}",
            get(catalog::get_product)
                .put(catalog::update_product)
                .delete(catalog::delete_product),
        )
        .route(
            "/catalog/products/{id}/photo",
            post(catalog::product_photo).layer(axum::extract::DefaultBodyLimit::max(
                crate::storage::MAX_UPLOAD + 64 * 1024,
            )),
        )
        .route("/catalog/import", post(catalog::import))
        // Agenda
        .route("/agenda", get(agenda::view))
        .route(
            "/agenda/settings",
            get(agenda::get_settings).put(agenda::put_settings),
        )
        .route(
            "/agenda/noshow",
            get(noshow::get_settings).put(noshow::put_settings),
        )
        .route(
            "/agenda/appointments/{id}/risk",
            get(noshow::appointment_risk),
        )
        .route(
            "/agenda/appointments/{id}/deposit",
            post(noshow::post_deposit),
        )
        .route("/agenda/appointments", post(agenda::create))
        .route(
            "/agenda/appointments/{id}",
            get(agenda::get).put(agenda::update).delete(agenda::delete),
        )
        .route("/agenda/appointments/{id}/status", post(agenda::set_status))
        .route("/agenda/items/{id}/move", post(agenda::move_item))
        .route("/agenda/recurrence/preview", post(agenda::preview))
        .route("/agenda/availability", get(agenda::availability))
        .route("/agenda/resources", get(agenda::resource_view))
        .route(
            "/agenda/reception",
            get(reception::get_link)
                .post(reception::create_link)
                .delete(reception::delete_link),
        )
        .route("/public/reception/{token}", get(reception::public_view))
        .route(
            "/public/membership/{token}",
            get(memberships::public_get).post(memberships::public_post),
        )
        .route(
            "/public/image-term/{token}",
            get(gallery::public_term).post(gallery::public_sign),
        )
        .route(
            "/public/checkin/{token}",
            get(reception::public_checkin_page).post(reception::public_checkin),
        )
        .route("/agenda/blocks", post(agenda::create_block))
        .route("/agenda/blocks/{id}", delete(agenda::delete_block))
        .route(
            "/agenda/waitlist",
            get(agenda::list_waitlist).post(agenda::add_waitlist),
        )
        .route(
            "/agenda/waitlist/{id}/status",
            post(agenda::waitlist_status),
        )
        .route(
            "/public/waitlist/{token}",
            get(agenda::public_get).post(agenda::public_accept),
        )
        // Comandas
        .route("/orders", get(orders::list).post(orders::create))
        .route("/orders/quick", post(orders::quick_sale))
        .route(
            "/orders/from-appointment/{id}",
            post(orders::from_appointment),
        )
        .route("/orders/{id}", get(orders::get).put(orders::update))
        .route("/orders/{id}/items", post(orders::add_item))
        .route(
            "/orders/{id}/items/{item}",
            put(orders::update_item).delete(orders::delete_item),
        )
        .route("/orders/{id}/bill", post(orders::bill))
        .route(
            "/orders/{id}/coupon",
            post(orders::apply_coupon).delete(orders::remove_coupon),
        )
        .route("/orders/{id}/cancel", post(orders::cancel))
        .route("/orders/{id}/reopen", post(orders::reopen))
        .route("/orders/{id}/receipt", post(orders::receipt))
        .route("/orders/{id}/print", get(devices::order_print))
        .route("/cash/drawer", post(devices::drawer))
        .route("/public/receipt/{token}", get(orders::public_receipt))
        // Financeiro
        .route(
            "/finance/accounts",
            get(finance::accounts).post(finance::create_account),
        )
        .route(
            "/finance/accounts/{id}",
            put(finance::update_account).delete(finance::delete_account),
        )
        .route(
            "/finance/payment-methods",
            get(finance::payment_methods).post(finance::create_method),
        )
        .route(
            "/finance/payment-methods/{id}",
            put(finance::update_method).delete(finance::delete_method),
        )
        .route(
            "/finance/categories",
            get(finance::categories).post(finance::create_category),
        )
        .route(
            "/finance/categories/{id}",
            put(finance::update_category).delete(finance::delete_category),
        )
        .route(
            "/finance/entries",
            get(finance::entries).post(finance::create_entry),
        )
        .route(
            "/finance/entries/{id}",
            get(finance::entry)
                .put(finance::update_entry)
                .delete(finance::cancel_entry),
        )
        .route("/finance/entries/{id}/settle", post(finance::settle))
        .route("/finance/entries/{id}/unsettle", post(finance::unsettle))
        .route("/finance/entries/{id}/check", post(finance::check_entry))
        .route("/finance/transfers", post(finance::transfer))
        .route("/finance/summary", get(finance::summary))
        .route(
            "/finance/settings",
            get(finance::get_settings).put(finance::put_settings),
        )
        .route("/orders/{id}/pix", post(finance::create_pix))
        .route("/pix/charges/{id}", get(finance::get_pix))
        .route("/pix/charges/{id}/simulate", post(finance::simulate_pix))
        .route("/public/pix/webhook", post(finance::pix_webhook))
        // Caixa
        .route("/cash/current", get(cash::current))
        .route("/cash/sessions", get(cash::list).post(cash::open))
        .route("/cash/sessions/{id}", get(cash::get))
        .route("/cash/sessions/{id}/moves", post(cash::add_move))
        .route("/cash/sessions/{id}/close", post(cash::close))
        .route("/cash/sessions/{id}/check", post(cash::check))
        .route("/cash/sessions/{id}/reopen", post(cash::reopen))
        // Comissões
        .route(
            "/commissions/settings",
            get(commissions::get_settings).put(commissions::put_settings),
        )
        .route(
            "/commissions/professionals/{id}/rules",
            get(commissions::get_pro_rules).put(commissions::put_pro_rules),
        )
        .route("/commissions/lines", get(commissions::lines))
        .route(
            "/commissions/lines/{id}/reverse",
            post(commissions::reverse_line),
        )
        .route("/commissions/summary", get(commissions::summary))
        .route("/commissions/simulate", get(commissions::simulate))
        .route(
            "/commissions/adjustments",
            post(commissions::create_adjustment),
        )
        .route(
            "/commissions/closings",
            get(commissions::closings).post(commissions::close),
        )
        .route("/commissions/closings/pay", post(commissions::pay))
        .route("/commissions/closings/{id}", get(commissions::closing))
        .route("/commissions/closings/{id}/unpay", post(commissions::unpay))
        .route(
            "/commissions/closings/{id}/cancel",
            post(commissions::cancel),
        )
        .route(
            "/commissions/closings/{id}/receipt",
            post(commissions::send_receipt),
        )
        .route("/commissions/closings/{id}/sign", post(commissions::sign))
        .route(
            "/public/commission-receipt/{token}",
            get(commissions::public_receipt),
        )
        .route(
            "/public/commission-receipt/{token}/sign",
            post(commissions::public_sign),
        )
        // Anamneses e documentos (AN-01 a AN-03)
        .route(
            "/form-templates",
            get(forms::templates).post(forms::create_template),
        )
        .route("/form-templates/variables", get(forms::variables))
        .route("/form-templates/preview", post(forms::preview))
        .route("/form-templates/{id}", put(forms::update_template))
        .route(
            "/form-templates/{id}/duplicate",
            post(forms::duplicate_template),
        )
        .route(
            "/clients/{id}/forms",
            get(forms::client_forms).post(forms::create_form),
        )
        .route("/client-forms/{id}", get(forms::get_form))
        .route("/client-forms/{id}/link", post(forms::link))
        .route("/client-forms/{id}/cancel", post(forms::cancel))
        .route("/client-forms/{id}/pdf", get(forms::pdf))
        .route("/public/client-form/{token}", get(forms::public_get))
        .route("/public/client-form/{token}/sign", post(forms::public_sign))
        .route("/public/client-form/{token}/pdf", get(forms::public_pdf))
        // Metas (CO-08) e contrato de parceria (CO-09)
        .route("/goals", get(goals::list).post(goals::create))
        .route("/goals/copy", post(goals::copy))
        .route("/goals/{id}", put(goals::update).delete(goals::delete))
        .route("/goals/{id}/bonus", post(goals::bonus))
        .route(
            "/partner-contracts",
            get(partners::list).post(partners::create),
        )
        .route("/partner-contracts/suggest", get(partners::suggest))
        .route(
            "/partner-contracts/{id}",
            get(partners::get).put(partners::update),
        )
        .route("/partner-contracts/{id}/send", post(partners::send))
        .route("/partner-contracts/{id}/link", post(partners::link))
        .route("/partner-contracts/{id}/sign", post(partners::sign))
        .route(
            "/partner-contracts/{id}/terminate",
            post(partners::terminate),
        )
        .route("/partner-contracts/{id}/renew", post(partners::renew))
        .route(
            "/public/partner-contract/{token}",
            get(partners::public_get),
        )
        .route(
            "/public/partner-contract/{token}/sign",
            post(partners::public_sign),
        )
        // Estoque e compras
        .route("/stock/positions", get(stock::positions))
        .route("/stock/movements", get(stock::movements))
        .route("/stock/adjustments", post(stock::adjust))
        .route("/stock/transfers", post(stock::transfer))
        .route("/stock/lots", get(stock_ops::lots))
        .route(
            "/stock/requests",
            get(stock_ops::requests).post(stock_ops::create_request),
        )
        .route(
            "/stock/requests/{id}/status",
            post(stock_ops::request_status),
        )
        .route(
            "/stock/inventories",
            get(stock_ops::inventories).post(stock_ops::start_inventory),
        )
        .route("/stock/inventories/{id}", get(stock_ops::inventory))
        .route(
            "/stock/inventories/{id}/items/{product}",
            put(stock_ops::count_item),
        )
        .route(
            "/stock/inventories/{id}/close",
            post(stock_ops::close_inventory),
        )
        .route(
            "/stock/inventories/{id}/cancel",
            post(stock_ops::cancel_inventory),
        )
        // Financeiro V1.5: conciliação, resultado, contador e notas fiscais
        .route(
            "/finance/statements",
            get(reconcile::imports)
                .post(reconcile::import)
                .layer(axum::extract::DefaultBodyLimit::max(4 * 1024 * 1024)),
        )
        .route("/finance/statements/{id}", get(reconcile::import_detail))
        .route(
            "/finance/statement-lines/{id}/match",
            post(reconcile::match_line),
        )
        .route(
            "/finance/statement-lines/{id}/unmatch",
            post(reconcile::unmatch_line),
        )
        .route(
            "/finance/statement-lines/{id}/ignore",
            post(reconcile::ignore_line),
        )
        .route(
            "/finance/statement-lines/{id}/create",
            post(reconcile::create_from_line),
        )
        .route("/finance/fee-divergences", get(reconcile::divergences))
        .route("/finance/dre", get(finance_reports::dre))
        .route("/finance/cash-flow", get(finance_reports::cash_flow))
        .route(
            "/finance/accounting-export",
            get(finance_reports::accounting_export),
        )
        .route(
            "/fiscal/settings",
            get(fiscal::settings).put(fiscal::set_settings),
        )
        .route("/fiscal/documents", get(fiscal::documents))
        .route("/fiscal/documents/{id}/xml", get(fiscal::xml))
        .route("/fiscal/documents/{id}/cancel", post(fiscal::cancel))
        .route("/fiscal/documents/{id}/reissue", post(fiscal::reissue))
        .route("/orders/{id}/invoices", post(fiscal::issue))
        .route(
            "/stock/nfe/preview",
            post(stock_ops::nfe_preview)
                .layer(axum::extract::DefaultBodyLimit::max(3 * 1024 * 1024)),
        )
        .route(
            "/stock/nfe/import",
            post(stock_ops::nfe_import)
                .layer(axum::extract::DefaultBodyLimit::max(3 * 1024 * 1024)),
        )
        .route(
            "/stock/suppliers",
            get(stock::suppliers).post(stock::create_supplier),
        )
        .route(
            "/stock/suppliers/{id}",
            put(stock::update_supplier).delete(stock::delete_supplier),
        )
        .route(
            "/stock/purchases",
            get(stock::purchases).post(stock::create_purchase),
        )
        .route("/stock/purchases/split", get(stock::split))
        .route(
            "/stock/purchases/{id}",
            get(stock::purchase).put(stock::update_purchase),
        )
        .route("/stock/purchases/{id}/receive", post(stock::receive))
        .route("/stock/purchases/{id}/cancel", post(stock::cancel))
        // Lembretes, automações e central de mensagens (MK-04 a MK-06)
        .route("/automations", get(automations::list))
        .route("/automations/run", post(automations::run_now))
        .route("/automations/{kind}", put(automations::update))
        .route("/messages", get(automations::messages))
        .route("/messages/settings", put(automations::settings))
        .route("/messages/{id}/resend", post(automations::resend))
        // Caixa de entrada do WhatsApp (MK-07)
        .route("/inbox", get(inbox::list))
        .route("/inbox/settings", put(inbox::settings))
        .route("/inbox/simulate", post(inbox::simulate))
        .route("/inbox/{id}", get(inbox::get))
        .route("/inbox/{id}/reply", post(inbox::reply))
        .route("/inbox/{id}/assign", post(inbox::assign))
        .route("/inbox/{id}/close", post(inbox::close))
        .route("/inbox/{id}/reopen", post(inbox::reopen))
        .route("/inbox/{id}/client", post(inbox::link_client))
        .route("/inbox/{id}/assistant", post(concierge::pause))
        .route("/assistant", get(concierge::get).put(concierge::put))
        .route("/units", get(units::list).post(units::create))
        .route("/units/{id}", put(units::update).delete(units::archive))
        .route("/team/user-units", get(units::user_units))
        .route("/team/users/{id}/units", put(units::set_user_units))
        .route("/reports/units", get(units::report))
        .route("/reports/retrospective", get(retro::get))
        .route("/reports/retrospective/share", post(retro::share))
        .route("/public/retrospective/{token}", get(retro::public))
        .route("/listings", get(listing::get))
        .route("/listings/settings", put(listing::put_settings))
        .route("/listings/sync", post(listing::post_sync))
        .route("/listings/feed", get(listing::feed))
        .route("/partners/google/v3/{method}", post(listing::google))
        .route(
            "/quick-replies",
            get(inbox::quick_list).post(inbox::quick_create),
        )
        .route("/quick-replies/{id}", put(inbox::quick_update))
        // Cashback por item (MK-10)
        .route("/cashback", get(cashback::get).put(cashback::put))
        .route("/cashback/items/{kind}/{id}", put(cashback::set_rate))
        .route(
            "/public/appointment/{token}",
            get(automations::public_appointment).post(automations::public_appointment_action),
        )
        .route(
            "/public/messages/whatsapp",
            get(automations::whatsapp_verify).post(automations::whatsapp_status),
        )
        // Página do salão e reserva online (MK-01 a MK-03)
        .route("/public/salon/{slug}", get(booking::salon_page))
        .route("/public/salon/{slug}/slots", get(booking::slots))
        .route(
            "/public/salon/{slug}/referral/{code}",
            get(loyalty::public_referral),
        )
        .route("/public/salon/{slug}/book", post(booking::book))
        .route("/public/salon/{slug}/photos/{id}", get(booking::photo))
        .route(
            "/public-page",
            get(booking::get_settings).put(booking::put_settings),
        )
        .route("/public-page/photos", post(booking::upload_photo))
        // Avaliações (MK-09)
        .route(
            "/public/review/{token}",
            get(reviews::public_form).post(reviews::public_submit),
        )
        .route("/reviews", get(reviews::list))
        .route("/reviews/{id}/followup", put(reviews::followup))
        .route("/reviews/{id}/visibility", put(reviews::visibility))
        // Promoções e cupons
        .route(
            "/promotions",
            get(promotions::list).post(promotions::create),
        )
        .route("/promotions/{id}", put(promotions::update))
        .route("/reports/dashboard", get(reports::dashboard))
        .route("/reports/finance", get(reports::finance))
        .route("/reports/appointments", get(reports::appointments))
        .route("/reports/clients", get(reports::clients))
        .route("/reports/export", post(reports::export))
        .route("/reports/professionals", get(reports_v15::professionals))
        .route("/reports/sales", get(reports_v15::sales))
        .route("/reports/stock", get(reports_v15::stock))
        .route("/reports/messages", get(reports_v15::messages))
        .route(
            "/reports/favorites",
            get(reports_v15::favorites).post(reports_v15::add_favorite),
        )
        .route(
            "/reports/favorites/{id}",
            delete(reports_v15::delete_favorite),
        )
        .route(
            "/reports/schedules",
            get(reports_v15::schedules).post(reports_v15::create_schedule),
        )
        .route("/reports/schedules/{id}", put(reports_v15::update_schedule))
        .route("/reports/schedules/{id}/send", post(reports_v15::send_now))
        .route("/subscription", get(subscription::get))
        .route("/subscription/billing-day", put(subscription::set_day))
        .route("/subscription/plan", put(subscription::set_plan))
        .route("/subscription/cancel", post(subscription::cancel))
        .route("/subscription/reactivate", post(subscription::reactivate))
        .route("/subscription/invoices/{id}/pay", post(subscription::pay))
        .route("/public/billing/webhook", post(subscription::webhook))
        .route("/integrations", get(integrations::get))
        .route("/integrations/keys", post(integrations::create_key))
        .route("/integrations/keys/{id}", delete(integrations::revoke_key))
        .route(
            "/integrations/webhooks",
            post(integrations::create_endpoint),
        )
        .route(
            "/integrations/webhooks/{id}",
            put(integrations::update_endpoint).delete(integrations::delete_endpoint),
        )
        .route(
            "/integrations/webhooks/{id}/secret",
            get(integrations::reveal_secret).post(integrations::rotate_secret),
        )
        .route(
            "/integrations/webhooks/{id}/test",
            post(integrations::test_endpoint),
        )
        .route("/integrations/deliveries", get(integrations::deliveries))
        .route(
            "/integrations/deliveries/{id}/retry",
            post(integrations::retry),
        )
        .route("/integrations/export", post(integrations::export))
        .route("/public/webhook-events", get(integrations::events))
        .route("/public/status", get(status::public))
        .route(
            "/support-access",
            get(status::support_get)
                .post(status::support_grant)
                .delete(status::support_revoke),
        )
        .route("/staff/login", post(backoffice::login))
        .route("/staff/logout", post(backoffice::logout))
        .route("/staff/me", get(backoffice::me))
        .route("/staff/overview", get(backoffice::overview))
        .route("/staff/metrics", get(backoffice::metrics))
        .route("/staff/support", get(backoffice::support_queue))
        .route("/staff/support/{tenant}/{id}", get(backoffice::support_get))
        .route(
            "/staff/support/{tenant}/{id}/reply",
            post(backoffice::support_reply),
        )
        .route(
            "/staff/support/{tenant}/{id}/close",
            post(backoffice::support_close),
        )
        .route("/staff/tenants", get(backoffice::tenants))
        .route("/staff/tenants/{id}", get(backoffice::tenant))
        .route(
            "/staff/tenants/{id}/flags/{key}",
            put(backoffice::set_tenant_flag),
        )
        .route(
            "/staff/tenants/{id}/support-session",
            post(backoffice::support_session),
        )
        .route("/staff/invoices", get(backoffice::invoices))
        .route("/staff/messages", get(backoffice::messages))
        .route(
            "/staff/flags",
            get(backoffice::flags).post(backoffice::save_flag),
        )
        .route("/staff/flags/{key}", delete(backoffice::delete_flag))
        .route(
            "/staff/incidents",
            get(backoffice::incidents).post(backoffice::create_incident),
        )
        .route(
            "/staff/incidents/{id}/updates",
            post(backoffice::update_incident),
        )
        .route(
            "/staff/team",
            get(backoffice::team).post(backoffice::add_staff),
        )
        .route("/staff/team/{id}/active", put(backoffice::set_staff_active))
        .route("/staff/log", get(backoffice::log))
        // Pacotes
        .route(
            "/packages/templates",
            get(packages::templates).post(packages::create_template),
        )
        .route("/packages/templates/{id}", put(packages::update_template))
        .route(
            "/membership-plans",
            get(memberships::list_plans).post(memberships::create_plan),
        )
        .route("/membership-plans/{id}", put(memberships::update_plan))
        .route(
            "/memberships",
            get(memberships::list).post(memberships::sell),
        )
        .route("/memberships/{id}", get(memberships::get))
        .route("/memberships/{id}/cancel", post(memberships::cancel))
        .route("/memberships/{id}/resume", post(memberships::resume))
        .route("/memberships/{id}/charge", post(memberships::charge_now))
        .route("/clients/{id}/memberships", get(memberships::of_client))
        .route(
            "/team/professionals/{id}/pix-key",
            get(payouts::get_key)
                .put(payouts::put_key)
                .delete(payouts::delete_key),
        )
        .route("/team/ranking", get(ranking::get))
        .route("/loyalty", get(loyalty::get))
        .route("/loyalty/settings", put(loyalty::put_settings))
        .route("/loyalty/rewards", post(loyalty::create_reward))
        .route("/loyalty/rewards/{id}", put(loyalty::update_reward))
        .route("/clients/{id}/loyalty", get(loyalty::client))
        .route("/clients/{id}/loyalty/redeem", post(loyalty::redeem))
        .route("/clients/{id}/loyalty/adjust", post(loyalty::adjust))
        .route("/stock/restock", get(restock::get))
        .route("/stock/restock/order", post(restock::order))
        .route("/stock/restock/settings", put(restock::put_settings))
        .route("/stock/consumption", get(restock::consumption))
        .route("/team/ranking/settings", put(ranking::put_settings))
        .route("/commissions/payouts/preview", get(payouts::preview))
        .route(
            "/commissions/payouts",
            get(payouts::batches).post(payouts::send),
        )
        .route("/commissions/payouts/{id}", get(payouts::batch))
        .route(
            "/commissions/payouts/items/{id}/check",
            post(payouts::check),
        )
        .route(
            "/commissions/closings/{id}/payouts",
            get(payouts::of_closing),
        )
        .route("/packages", get(packages::list))
        .route("/packages/available", get(packages::available))
        .route(
            "/packages/settings",
            get(packages::settings).put(packages::set_settings),
        )
        .route("/packages/sell", post(packages::sell))
        .route("/packages/{id}", get(packages::get))
        .route("/packages/{id}/extend", post(packages::extend))
        .route("/packages/{id}/adjust", post(packages::adjust))
        .route("/packages/{id}/cancel", post(packages::cancel))
        // Auditoria
        .route("/audit", get(audit::search))
}

async fn openapi() -> axum::Json<utoipa::openapi::OpenApi> {
    use utoipa::OpenApi;
    axum::Json(ApiDoc::openapi())
}
