use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
};

use crate::{
    auth::{AppState, create_token, decode_token, hash_password, verify_password},
    error::AppError,
    models::{AuthResponse, LoginRequest, RegisterUserRequest, Role, UserPublic, UserRow},
};

pub async fn login(
    State(state): State<AppState>,
    Json(payload): Json<LoginRequest>,
) -> Result<Json<AuthResponse>, AppError> {
    let email = payload.email.trim().to_lowercase();
    if email.is_empty() || payload.password.is_empty() {
        return Err(AppError::BadRequest(
            "Email and password are required".to_string(),
        ));
    }

    let user_row = sqlx::query_as::<_, UserRow>(
        "SELECT id, email, password_hash, full_name, role, phone, avatar_url, is_active, created_at, updated_at
         FROM users WHERE email = $1",
    )
    .bind(&email)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::Unauthorized("Invalid email or password".to_string()))?;

    if !user_row.is_active {
        return Err(AppError::Forbidden("Account is deactivated".to_string()));
    }

    let valid = verify_password(&payload.password, &user_row.password_hash)?;
    if !valid {
        return Err(AppError::Unauthorized(
            "Invalid email or password".to_string(),
        ));
    }

    let user: UserPublic = user_row
        .try_into()
        .map_err(|e: String| AppError::Internal(e))?;

    if let Some(expected) = payload.expected_role {
        if user.role != expected {
            return Err(AppError::Forbidden(format!(
                "This login portal is for '{}' accounts, not '{}'",
                expected.as_str(),
                user.role.as_str()
            )));
        }
    }

    let token = create_token(user.id, user.role, &state.jwt_secret)?;
    Ok(Json(AuthResponse { token, user }))
}

/// Registers a new user (Admin, Teacher, Student, or Parent).
/// - If no users exist yet in the database, allows bootstrapping the first Admin account without a token.
/// - Otherwise requires a valid Admin Bearer token.
pub async fn register_user(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<RegisterUserRequest>,
) -> Result<(StatusCode, Json<UserPublic>), AppError> {
    let user_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(&state.db)
        .await?;

    if user_count == 0 {
        if payload.role != Role::Admin {
            return Err(AppError::BadRequest(
                "First user must be registered with role 'admin'".to_string(),
            ));
        }
    } else {
        let auth_header = headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| AppError::Unauthorized("Admin Authorization required".to_string()))?;
        let token = auth_header
            .strip_prefix("Bearer ")
            .ok_or_else(|| AppError::Unauthorized("Expected Bearer token".to_string()))?;
        let claims = decode_token(token, &state.jwt_secret)?;
        if claims.role != Role::Admin {
            return Err(AppError::Forbidden(
                "Only administrators can register new accounts".to_string(),
            ));
        }
    }

    let email = payload.email.trim().to_lowercase();
    if email.is_empty() || payload.password.len() < 6 || payload.full_name.trim().is_empty() {
        return Err(AppError::BadRequest(
            "Valid email, full_name, and password (min 6 chars) are required".to_string(),
        ));
    }

    let password_hash = hash_password(&payload.password)?;
    let mut tx = state.db.begin().await?;

    let created_row = sqlx::query_as::<_, UserRow>(
        "INSERT INTO users (email, password_hash, full_name, role, phone)
         VALUES ($1, $2, $3, $4, $5)
         RETURNING id, email, password_hash, full_name, role, phone, avatar_url, is_active, created_at, updated_at",
    )
    .bind(&email)
    .bind(&password_hash)
    .bind(payload.full_name.trim())
    .bind(payload.role.as_str())
    .bind(payload.phone.as_deref())
    .fetch_one(&mut *tx)
    .await?;

    match payload.role {
        Role::SuperAdmin | Role::Admin | Role::Accountant => {}
        Role::Teacher => {
            let employee_code = payload
                .employee_code
                .unwrap_or_else(|| format!("TCH-{}", &created_row.id.to_string()[..8]));
            let department = payload.department.unwrap_or_else(|| "General".to_string());
            let subject = payload
                .subject_specialization
                .unwrap_or_else(|| "Core".to_string());

            sqlx::query(
                "INSERT INTO teacher_profiles (user_id, employee_code, department, subject_specialization, qualification)
                 VALUES ($1, $2, $3, $4, $5)",
            )
            .bind(created_row.id)
            .bind(employee_code)
            .bind(department)
            .bind(subject)
            .bind(payload.qualification)
            .execute(&mut *tx)
            .await?;
        }
        Role::Student => {
            let admission_no = payload
                .admission_no
                .unwrap_or_else(|| format!("ADM-{}", &created_row.id.to_string()[..8]));

            sqlx::query(
                "INSERT INTO student_profiles (user_id, admission_no, class_id, roll_no, date_of_birth, address)
                 VALUES ($1, $2, $3, $4, $5, $6)",
            )
            .bind(created_row.id)
            .bind(admission_no)
            .bind(payload.class_id)
            .bind(payload.roll_no)
            .bind(payload.date_of_birth)
            .bind(payload.address)
            .execute(&mut *tx)
            .await?;
        }
        Role::Parent => {
            sqlx::query(
                "INSERT INTO parent_profiles (user_id, occupation, address)
                 VALUES ($1, $2, $3)",
            )
            .bind(created_row.id)
            .bind(payload.occupation)
            .bind(payload.address)
            .execute(&mut *tx)
            .await?;
        }
    }

    tx.commit().await?;

    let public_user: UserPublic = created_row
        .try_into()
        .map_err(|e: String| AppError::Internal(e))?;

    Ok((StatusCode::CREATED, Json(public_user)))
}
