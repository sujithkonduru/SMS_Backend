use axum::{
    Json,
    extract::{Path, State},
};
use uuid::Uuid;

use crate::{
    auth::{AppState, AuthUser},
    error::AppError,
    models::{
        FeeInvoice, LinkedChildSummary, LinkedChildWithFees, ParentFeeSummary, ParentProfile,
        ProfileResponse, Role, RoleProfileDetails, StudentProfile, TeacherProfile,
        UpdateProfileRequest, UserPublic, UserRow,
    },
};

pub async fn get_profile(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<ProfileResponse>, AppError> {
    let user_row = sqlx::query_as::<_, UserRow>(
        "SELECT id, email, password_hash, full_name, role, phone, avatar_url, is_active, created_at, updated_at
         FROM users WHERE id = $1",
    )
    .bind(auth.user_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("User not found".to_string()))?;

    let user: UserPublic = user_row
        .try_into()
        .map_err(|e: String| AppError::Internal(e))?;

    let details = match user.role {
        Role::SuperAdmin | Role::Admin => RoleProfileDetails::Admin {
            permissions: vec![
                "manage_users",
                "manage_classes",
                "manage_attendance",
                "manage_fees",
                "manage_announcements",
            ],
        },
        Role::Accountant => RoleProfileDetails::Admin {
            permissions: vec![
                "collect_fees",
                "record_offline_payments",
                "generate_receipts",
                "view_fee_reports",
            ],
        },
        Role::Teacher => {
            let profile = sqlx::query_as::<_, TeacherProfile>(
                "SELECT user_id, employee_code, department, subject_specialization, qualification
                 FROM teacher_profiles WHERE user_id = $1",
            )
            .bind(user.id)
            .fetch_optional(&state.db)
            .await?;

            RoleProfileDetails::Teacher { profile }
        }
        Role::Student => {
            let profile = sqlx::query_as::<_, StudentProfile>(
                "SELECT user_id, admission_no, class_id, roll_no, date_of_birth, address
                 FROM student_profiles WHERE user_id = $1",
            )
            .bind(user.id)
            .fetch_optional(&state.db)
            .await?;

            let class_name = if let Some(ref sp) = profile {
                if let Some(class_id) = sp.class_id {
                    sqlx::query_scalar::<_, String>(
                        "SELECT name || ' - ' || section FROM classes WHERE id = $1",
                    )
                    .bind(class_id)
                    .fetch_optional(&state.db)
                    .await?
                } else {
                    None
                }
            } else {
                None
            };

            RoleProfileDetails::Student {
                profile,
                class_name,
            }
        }
        Role::Parent => {
            let (profile, fee_summary, children) =
                build_parent_profile_details(&state, user.id).await?;

            RoleProfileDetails::Parent {
                profile,
                fee_summary,
                children,
            }
        }
    };

    Ok(Json(ProfileResponse { user, details }))
}

async fn build_parent_profile_details(
    state: &AppState,
    parent_id: Uuid,
) -> Result<(Option<ParentProfile>, ParentFeeSummary, Vec<LinkedChildWithFees>), AppError> {
    let profile = sqlx::query_as::<_, ParentProfile>(
        "SELECT user_id, occupation, address FROM parent_profiles WHERE user_id = $1",
    )
    .bind(parent_id)
    .fetch_optional(&state.db)
    .await?;

    let child_rows = sqlx::query_as::<_, LinkedChildSummary>(
        "SELECT s.user_id AS student_id,
                u.full_name,
                u.email,
                u.phone,
                s.admission_no,
                c.name AS class_name,
                c.section,
                c.academic_year,
                s.roll_no,
                s.date_of_birth,
                s.address,
                ps.relationship,
                (SELECT COALESCE(SUM(f.amount_paise), 0)::BIGINT FROM fee_invoices f WHERE f.student_id = s.user_id) AS total_fee_paise,
                (SELECT COALESCE(SUM(f.amount_paise), 0)::BIGINT FROM fee_invoices f WHERE f.student_id = s.user_id AND f.status = 'paid') AS paid_fee_paise,
                (SELECT COALESCE(SUM(f.amount_paise), 0)::BIGINT FROM fee_invoices f WHERE f.student_id = s.user_id AND f.status != 'paid') AS remaining_fee_paise
         FROM parent_students ps
         JOIN users u ON u.id = ps.student_id
         JOIN student_profiles s ON s.user_id = ps.student_id
         LEFT JOIN classes c ON c.id = s.class_id
         WHERE ps.parent_id = $1
         ORDER BY u.full_name",
    )
    .bind(parent_id)
    .fetch_all(&state.db)
    .await?;

    let mut children = Vec::with_capacity(child_rows.len());
    let mut total_fee_paise = 0i64;
    let mut paid_fee_paise = 0i64;
    let mut remaining_fee_paise = 0i64;

    for child in child_rows {
        total_fee_paise += child.total_fee_paise;
        paid_fee_paise += child.paid_fee_paise;
        remaining_fee_paise += child.remaining_fee_paise;

        let fee_invoices = sqlx::query_as::<_, FeeInvoice>(
            "SELECT id, student_id, title, amount_paise, due_date, status, paid_at
             FROM fee_invoices WHERE student_id = $1
             ORDER BY due_date DESC",
        )
        .bind(child.student_id)
        .fetch_all(&state.db)
        .await?;

        children.push(LinkedChildWithFees {
            student: child,
            fee_invoices,
        });
    }

    Ok((
        profile,
        ParentFeeSummary {
            total_fee_paise,
            paid_fee_paise,
            remaining_fee_paise,
        },
        children,
    ))
}

/// Dedicated Parent Profile endpoint (for logged-in Parent).
pub async fn get_parent_profile(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<ProfileResponse>, AppError> {
    auth.require_any(&[Role::Parent])?;
    get_profile(State(state), auth).await
}

/// Admin (or the Parent themselves) can fetch a specific Parent's full profile with student & fee details.
pub async fn get_parent_profile_by_id(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(parent_id): Path<Uuid>,
) -> Result<Json<ProfileResponse>, AppError> {
    if auth.role != Role::Admin && !(auth.role == Role::Parent && auth.user_id == parent_id) {
        return Err(AppError::Forbidden(
            "Not authorized to view this parent's profile".to_string(),
        ));
    }

    let user_row = sqlx::query_as::<_, UserRow>(
        "SELECT id, email, password_hash, full_name, role, phone, avatar_url, is_active, created_at, updated_at
         FROM users WHERE id = $1 AND role = 'parent'",
    )
    .bind(parent_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Parent account not found".to_string()))?;

    let user: UserPublic = user_row
        .try_into()
        .map_err(|e: String| AppError::Internal(e))?;

    let (profile, fee_summary, children) = build_parent_profile_details(&state, parent_id).await?;

    Ok(Json(ProfileResponse {
        user,
        details: RoleProfileDetails::Parent {
            profile,
            fee_summary,
            children,
        },
    }))
}

pub async fn update_profile(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<UpdateProfileRequest>,
) -> Result<Json<ProfileResponse>, AppError> {
    let mut tx = state.db.begin().await?;

    sqlx::query(
        "UPDATE users
         SET full_name = COALESCE($1, full_name),
             phone = COALESCE($2, phone),
             avatar_url = COALESCE($3, avatar_url),
             updated_at = NOW()
         WHERE id = $4",
    )
    .bind(payload.full_name.as_deref())
    .bind(payload.phone.as_deref())
    .bind(payload.avatar_url.as_deref())
    .bind(auth.user_id)
    .execute(&mut *tx)
    .await?;

    match auth.role {
        Role::SuperAdmin | Role::Admin | Role::Accountant => {}
        Role::Teacher => {
            if payload.qualification.is_some() {
                sqlx::query(
                    "UPDATE teacher_profiles
                     SET qualification = COALESCE($1, qualification)
                     WHERE user_id = $2",
                )
                .bind(payload.qualification.as_deref())
                .bind(auth.user_id)
                .execute(&mut *tx)
                .await?;
            }
        }
        Role::Student => {
            if payload.address.is_some() {
                sqlx::query(
                    "UPDATE student_profiles
                     SET address = COALESCE($1, address)
                     WHERE user_id = $2",
                )
                .bind(payload.address.as_deref())
                .bind(auth.user_id)
                .execute(&mut *tx)
                .await?;
            }
        }
        Role::Parent => {
            if payload.occupation.is_some() || payload.address.is_some() {
                sqlx::query(
                    "UPDATE parent_profiles
                     SET occupation = COALESCE($1, occupation),
                         address = COALESCE($2, address)
                     WHERE user_id = $3",
                )
                .bind(payload.occupation.as_deref())
                .bind(payload.address.as_deref())
                .bind(auth.user_id)
                .execute(&mut *tx)
                .await?;
            }
        }
    }

    tx.commit().await?;
    get_profile(State(state), auth).await
}
