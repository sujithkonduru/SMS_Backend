mod auth;
mod config;
mod error;
mod handlers;
mod models;
mod modules;

use axum::{
    Router,
    http::{Method, header},
    routing::{get, post},
};
use sqlx::postgres::PgPoolOptions;
use tower_http::{cors::CorsLayer, trace::TraceLayer};
use tracing_subscriber::{EnvFilter, fmt};

use crate::{auth::AppState, config::AppConfig};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();

    fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info,rust_learning=debug")),
        )
        .init();

    let cfg = AppConfig::from_env()?;
    let db = PgPoolOptions::new()
        .max_connections(10)
        .connect(&cfg.database_url)
        .await?;

    // Run PostgreSQL migrations automatically on startup
    sqlx::migrate!("./migrations").run(&db).await?;

    let state = AppState {
        db,
        jwt_secret: cfg.jwt_secret,
    };

    let cors = CorsLayer::new()
        .allow_origin([
            "http://localhost:5173".parse().unwrap(),
            "http://localhost:3000".parse().unwrap(),
        ])
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::DELETE,
            Method::PATCH,
            Method::OPTIONS,
        ])
        .allow_headers([header::CONTENT_TYPE, header::AUTHORIZATION]);

    let app = Router::new()
        // Health
        .route("/api/health", get(handlers::sms::health))
        // Authentication (supports Admin, Teacher, Student, Parent)
        .route("/api/auth/login", post(handlers::auth::login))
        .route("/api/auth/register", post(handlers::auth::register_user))
        // Role-based Dashboards
        .route("/api/dashboard", get(handlers::dashboard::get_dashboard))
        .route("/api/dashboard/admin", get(handlers::dashboard::admin_dashboard))
        .route("/api/dashboard/teacher", get(handlers::dashboard::teacher_dashboard))
        .route("/api/dashboard/student", get(handlers::dashboard::student_dashboard))
        .route("/api/dashboard/parent", get(handlers::dashboard::parent_dashboard))
        // Role-specific Profile
        .route(
            "/api/profile",
            get(handlers::profile::get_profile).put(handlers::profile::update_profile),
        )
        .route("/api/profile/parent", get(handlers::profile::get_parent_profile))
        .route(
            "/api/profile/parent/{parent_id}",
            get(handlers::profile::get_parent_profile_by_id),
        )
        // Core SMS Resources
        .route(
            "/api/classes",
            get(handlers::sms::list_classes).post(handlers::sms::create_class),
        )
        .route("/api/attendance", post(handlers::sms::mark_attendance))
        .route(
            "/api/attendance/student/{student_id}",
            get(handlers::sms::student_attendance),
        )
        .route(
            "/api/attendance/teacher",
            get(handlers::sms::list_teacher_attendance).post(handlers::sms::mark_teacher_attendance),
        )
        .route(
            "/api/attendance/teacher/{teacher_id}",
            get(handlers::sms::teacher_attendance_by_id),
        )
        .route("/api/fees", post(handlers::sms::create_fee_invoice))
        .route("/api/fees/{invoice_id}/pay", post(handlers::sms::mark_fee_paid))
        .route("/api/fees/student/{student_id}", get(handlers::sms::student_fees))
        .route(
            "/api/announcements",
            get(handlers::sms::list_announcements).post(handlers::sms::create_announcement),
        )
        .route("/api/parents/link", post(handlers::sms::link_parent_student))
        .merge(modules::fees::routes::router())
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(&cfg.server_addr).await?;
    tracing::info!(addr = %cfg.server_addr, "Stackenzo SMS backend listening");
    axum::serve(listener, app).await?;

    Ok(())
}
