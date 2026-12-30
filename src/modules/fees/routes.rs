use axum::{
    Router,
    routing::{get, post, put},
};

use crate::auth::AppState;

use super::handlers;

pub fn router() -> Router<AppState> {
    Router::new()
        // Multi-tenant Schools & Academic Years
        .route("/api/schools", get(handlers::list_schools).post(handlers::create_school))
        .route(
            "/api/academic-years",
            get(handlers::list_academic_years).post(handlers::create_academic_year),
        )
        // Fee Categories
        .route(
            "/api/fees/categories",
            get(handlers::list_fee_categories).post(handlers::create_fee_category),
        )
        // Fee Structures
        .route(
            "/api/fees/structures",
            get(handlers::list_fee_structures).post(handlers::create_fee_structure),
        )
        .route(
            "/api/fees/structures/{id}",
            get(handlers::get_fee_structure)
                .put(handlers::update_fee_structure)
                .delete(handlers::delete_fee_structure),
        )
        // Student Fee Accounts & Installments
        .route("/api/fees/assign", post(handlers::assign_fees))
        .route(
            "/api/fees/accounts/student/{student_id}",
            get(handlers::get_student_fee_overview),
        )
        .route("/api/fees/pending", get(handlers::list_pending_fee_accounts))
        .route("/api/fees/summary", get(handlers::fee_summary))
        .route("/api/fees/installments", post(handlers::replace_installments))
        .route(
            "/api/fees/installments/{student_id}",
            get(handlers::get_student_installments),
        )
        // Concessions & Approval
        .route(
            "/api/fees/concessions",
            get(handlers::list_concessions).post(handlers::create_concession),
        )
        .route(
            "/api/fees/concessions/{id}/approve",
            put(handlers::approve_concession).post(handlers::approve_concession),
        )
        // Payments (Online Gateway + Offline Collection)
        .route("/api/payments/create-order", post(handlers::create_payment_order))
        .route("/api/payments/verify", post(handlers::verify_online_payment))
        .route("/api/payments/webhook", post(handlers::payment_webhook))
        .route("/api/payments/offline", post(handlers::collect_offline_payment))
        .route("/api/payments/history", get(handlers::payment_history))
        // Receipts & Refunds
        .route("/api/receipts/{receipt_id}", get(handlers::get_receipt))
        .route(
            "/api/receipts/student/{student_id}",
            get(handlers::get_student_receipts),
        )
        .route("/api/fees/refunds", post(handlers::create_refund))
        .route(
            "/api/fees/refunds/{id}/approve",
            put(handlers::approve_refund).post(handlers::approve_refund),
        )
        // Financial Reports
        .route("/api/fees/reports/collection", get(handlers::report_collection))
        .route("/api/fees/reports/outstanding", get(handlers::report_outstanding))
        .route("/api/fees/reports/class-wise", get(handlers::report_class_wise))
}
