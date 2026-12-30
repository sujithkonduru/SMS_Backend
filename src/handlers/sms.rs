use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    auth::{AppState, AuthUser},
    error::AppError,
    models::{
        Announcement, AttendanceRecord, ClassInfo, CreateAnnouncementRequest, CreateClassRequest,
        CreateFeeInvoiceRequest, FeeInvoice, LinkParentStudentRequest, MarkAttendanceRequest,
        MarkTeacherAttendanceRequest, Role, TeacherAttendanceRecord,
    },
};

pub async fn health(State(state): State<AppState>) -> Result<Json<Value>, AppError> {
    sqlx::query("SELECT 1").execute(&state.db).await?;
    Ok(Json(json!({ "status": "ok", "service": "stackenzo-sms-backend" })))
}

pub async fn list_classes(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<Vec<ClassInfo>>, AppError> {
    auth.require_any(&[Role::Admin, Role::Teacher])?;
    let rows = sqlx::query_as::<_, ClassInfo>(
        "SELECT id, name, section, academic_year, class_teacher_id
         FROM classes ORDER BY academic_year DESC, name, section",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows))
}

pub async fn create_class(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<CreateClassRequest>,
) -> Result<(StatusCode, Json<ClassInfo>), AppError> {
    auth.require_any(&[Role::Admin])?;
    let created = sqlx::query_as::<_, ClassInfo>(
        "INSERT INTO classes (name, section, academic_year, class_teacher_id)
         VALUES ($1, $2, $3, $4)
         RETURNING id, name, section, academic_year, class_teacher_id",
    )
    .bind(payload.name.trim())
    .bind(payload.section.trim())
    .bind(payload.academic_year.trim())
    .bind(payload.class_teacher_id)
    .fetch_one(&state.db)
    .await?;

    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn mark_attendance(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<MarkAttendanceRequest>,
) -> Result<Json<AttendanceRecord>, AppError> {
    auth.require_any(&[Role::Admin, Role::Teacher])?;
    let status = payload.status.trim().to_lowercase();
    if !matches!(status.as_str(), "present" | "absent" | "late" | "excused") {
        return Err(AppError::BadRequest(
            "Status must be one of: present, absent, late, excused".to_string(),
        ));
    }

    let record = sqlx::query_as::<_, AttendanceRecord>(
        "INSERT INTO attendance (student_id, class_id, marked_by, attendance_date, status, remarks)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (student_id, attendance_date)
         DO UPDATE SET status = EXCLUDED.status, remarks = EXCLUDED.remarks, marked_by = EXCLUDED.marked_by
         RETURNING id, student_id, class_id, attendance_date, status, remarks",
    )
    .bind(payload.student_id)
    .bind(payload.class_id)
    .bind(auth.user_id)
    .bind(payload.attendance_date)
    .bind(status)
    .bind(payload.remarks.as_deref())
    .fetch_one(&state.db)
    .await?;

    Ok(Json(record))
}

async fn authorize_student_access(
    state: &AppState,
    auth: &AuthUser,
    student_id: Uuid,
) -> Result<(), AppError> {
    match auth.role {
        Role::Admin | Role::Teacher => Ok(()),
        Role::Student if auth.user_id == student_id => Ok(()),
        Role::Parent => {
            let linked: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM parent_students WHERE parent_id = $1 AND student_id = $2)",
            )
            .bind(auth.user_id)
            .bind(student_id)
            .fetch_one(&state.db)
            .await?;

            if linked {
                Ok(())
            } else {
                Err(AppError::Forbidden(
                    "You can only view records for your linked children".to_string(),
                ))
            }
        }
        _ => Err(AppError::Forbidden(
            "Not authorized to access this student's records".to_string(),
        )),
    }
}

pub async fn student_attendance(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(student_id): Path<Uuid>,
) -> Result<Json<Vec<AttendanceRecord>>, AppError> {
    authorize_student_access(&state, &auth, student_id).await?;
    let rows = sqlx::query_as::<_, AttendanceRecord>(
        "SELECT id, student_id, class_id, attendance_date, status, remarks
         FROM attendance WHERE student_id = $1
         ORDER BY attendance_date DESC LIMIT 60",
    )
    .bind(student_id)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(rows))
}

pub async fn create_fee_invoice(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<CreateFeeInvoiceRequest>,
) -> Result<(StatusCode, Json<FeeInvoice>), AppError> {
    auth.require_any(&[Role::Admin])?;
    let invoice = sqlx::query_as::<_, FeeInvoice>(
        "INSERT INTO fee_invoices (student_id, title, amount_paise, due_date)
         VALUES ($1, $2, $3, $4)
         RETURNING id, student_id, title, amount_paise, due_date, status, paid_at",
    )
    .bind(payload.student_id)
    .bind(payload.title.trim())
    .bind(payload.amount_paise)
    .bind(payload.due_date)
    .fetch_one(&state.db)
    .await?;

    Ok((StatusCode::CREATED, Json(invoice)))
}

pub async fn student_fees(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(student_id): Path<Uuid>,
) -> Result<Json<Vec<FeeInvoice>>, AppError> {
    authorize_student_access(&state, &auth, student_id).await?;
    let rows = sqlx::query_as::<_, FeeInvoice>(
        "SELECT id, student_id, title, amount_paise, due_date, status, paid_at
         FROM fee_invoices WHERE student_id = $1
         ORDER BY due_date DESC",
    )
    .bind(student_id)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(rows))
}

#[derive(Debug, Deserialize)]
pub struct AnnouncementFilter {
    pub target_role: Option<String>,
}

pub async fn list_announcements(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(filter): Query<AnnouncementFilter>,
) -> Result<Json<Vec<Announcement>>, AppError> {
    let role_filter = filter
        .target_role
        .as_deref()
        .map(|s| s.trim().to_lowercase());

    let rows = match auth.role {
        Role::SuperAdmin | Role::Admin | Role::Accountant => {
            sqlx::query_as::<_, Announcement>(
                "SELECT a.id, a.title, a.body, a.target_role,
                        s.full_name AS sender_name, s.role AS sender_role,
                        a.recipient_user_id, r.full_name AS recipient_name,
                        a.created_at
                 FROM announcements a
                 LEFT JOIN users s ON s.id = a.created_by
                 LEFT JOIN users r ON r.id = a.recipient_user_id
                 WHERE ($1::TEXT IS NULL OR a.target_role = $1)
                 ORDER BY a.created_at DESC LIMIT 50",
            )
            .bind(role_filter)
            .fetch_all(&state.db)
            .await?
        }
        Role::Teacher => {
            sqlx::query_as::<_, Announcement>(
                "SELECT a.id, a.title, a.body, a.target_role,
                        s.full_name AS sender_name, s.role AS sender_role,
                        a.recipient_user_id, r.full_name AS recipient_name,
                        a.created_at
                 FROM announcements a
                 LEFT JOIN users s ON s.id = a.created_by
                 LEFT JOIN users r ON r.id = a.recipient_user_id
                 WHERE (
                     a.target_role IN ('all', 'teacher')
                     OR a.created_by = $1
                 )
                 AND ($2::TEXT IS NULL OR a.target_role = $2)
                 ORDER BY a.created_at DESC LIMIT 50",
            )
            .bind(auth.user_id)
            .bind(role_filter)
            .fetch_all(&state.db)
            .await?
        }
        Role::Student | Role::Parent => {
            sqlx::query_as::<_, Announcement>(
                "SELECT a.id, a.title, a.body, a.target_role,
                        s.full_name AS sender_name, s.role AS sender_role,
                        a.recipient_user_id, r.full_name AS recipient_name,
                        a.created_at
                 FROM announcements a
                 LEFT JOIN users s ON s.id = a.created_by
                 LEFT JOIN users r ON r.id = a.recipient_user_id
                 WHERE (
                     a.target_role = 'all'
                     OR (
                         a.target_role = $1
                         AND (a.recipient_user_id IS NULL OR a.recipient_user_id = $2)
                     )
                 )
                 AND ($3::TEXT IS NULL OR a.target_role = $3)
                 ORDER BY a.created_at DESC LIMIT 50",
            )
            .bind(auth.role.as_str())
            .bind(auth.user_id)
            .bind(role_filter)
            .fetch_all(&state.db)
            .await?
        }
    };

    Ok(Json(rows))
}

pub async fn create_announcement(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<CreateAnnouncementRequest>,
) -> Result<(StatusCode, Json<Announcement>), AppError> {
    auth.require_any(&[Role::Admin, Role::Teacher])?;
    let target = payload.target_role.trim().to_lowercase();

    if !matches!(
        target.as_str(),
        "all" | "admin" | "teacher" | "student" | "parent"
    ) {
        return Err(AppError::BadRequest(
            "target_role must be all, admin, teacher, student, or parent".to_string(),
        ));
    }

    // Teachers (staff) can only announce to students or parents; only Admin can post main ('all') or staff ('teacher') announcements
    if auth.role == Role::Teacher && !matches!(target.as_str(), "student" | "parent") {
        return Err(AppError::Forbidden(
            "Teachers can only send announcements to 'student' or 'parent'".to_string(),
        ));
    }

    if let Some(recipient_id) = payload.recipient_user_id {
        let valid_recipient: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM users WHERE id = $1 AND ($2 = 'all' OR role = $2))",
        )
        .bind(recipient_id)
        .bind(&target)
        .fetch_one(&state.db)
        .await?;

        if !valid_recipient {
            return Err(AppError::BadRequest(
                "recipient_user_id does not match an active user with the specified target_role"
                    .to_string(),
            ));
        }
    }

    let inserted_id: Uuid = sqlx::query_scalar(
        "INSERT INTO announcements (title, body, target_role, created_by, recipient_user_id)
         VALUES ($1, $2, $3, $4, $5)
         RETURNING id",
    )
    .bind(payload.title.trim())
    .bind(payload.body.trim())
    .bind(&target)
    .bind(auth.user_id)
    .bind(payload.recipient_user_id)
    .fetch_one(&state.db)
    .await?;

    let created = sqlx::query_as::<_, Announcement>(
        "SELECT a.id, a.title, a.body, a.target_role,
                s.full_name AS sender_name, s.role AS sender_role,
                a.recipient_user_id, r.full_name AS recipient_name,
                a.created_at
         FROM announcements a
         LEFT JOIN users s ON s.id = a.created_by
         LEFT JOIN users r ON r.id = a.recipient_user_id
         WHERE a.id = $1",
    )
    .bind(inserted_id)
    .fetch_one(&state.db)
    .await?;

    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn link_parent_student(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<LinkParentStudentRequest>,
) -> Result<StatusCode, AppError> {
    auth.require_any(&[Role::Admin])?;
    sqlx::query(
        "INSERT INTO parent_students (parent_id, student_id, relationship)
         VALUES ($1, $2, $3)
         ON CONFLICT (parent_id, student_id) DO UPDATE SET relationship = EXCLUDED.relationship",
    )
    .bind(payload.parent_id)
    .bind(payload.student_id)
    .bind(payload.relationship.as_deref().unwrap_or("Guardian"))
    .execute(&state.db)
    .await?;

    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct TeacherAttendanceFilter {
    pub date: Option<NaiveDate>,
}

/// Admin marks or updates attendance for a teacher.
pub async fn mark_teacher_attendance(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<MarkTeacherAttendanceRequest>,
) -> Result<Json<TeacherAttendanceRecord>, AppError> {
    auth.require_any(&[Role::Admin])?;
    let status = payload.status.trim().to_lowercase();
    if !matches!(status.as_str(), "present" | "absent" | "late" | "on_leave") {
        return Err(AppError::BadRequest(
            "Status must be one of: present, absent, late, on_leave".to_string(),
        ));
    }

    let is_teacher: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM users WHERE id = $1 AND role = 'teacher')",
    )
    .bind(payload.teacher_id)
    .fetch_one(&state.db)
    .await?;

    if !is_teacher {
        return Err(AppError::NotFound("Teacher account not found".to_string()));
    }

    let inserted_id: Uuid = sqlx::query_scalar(
        "INSERT INTO teacher_attendance (teacher_id, marked_by, attendance_date, status, remarks)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (teacher_id, attendance_date)
         DO UPDATE SET status = EXCLUDED.status, remarks = EXCLUDED.remarks, marked_by = EXCLUDED.marked_by
         RETURNING id",
    )
    .bind(payload.teacher_id)
    .bind(auth.user_id)
    .bind(payload.attendance_date)
    .bind(status)
    .bind(payload.remarks.as_deref())
    .fetch_one(&state.db)
    .await?;

    let record = sqlx::query_as::<_, TeacherAttendanceRecord>(
        "SELECT ta.id, ta.teacher_id, u.full_name AS teacher_name, tp.employee_code,
                ta.attendance_date, ta.status, ta.remarks
         FROM teacher_attendance ta
         JOIN users u ON u.id = ta.teacher_id
         LEFT JOIN teacher_profiles tp ON tp.user_id = ta.teacher_id
         WHERE ta.id = $1",
    )
    .bind(inserted_id)
    .fetch_one(&state.db)
    .await?;

    Ok(Json(record))
}

/// Admin lists teacher attendance records (optionally filtered by ?date=YYYY-MM-DD).
pub async fn list_teacher_attendance(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(filter): Query<TeacherAttendanceFilter>,
) -> Result<Json<Vec<TeacherAttendanceRecord>>, AppError> {
    auth.require_any(&[Role::Admin])?;
    let rows = sqlx::query_as::<_, TeacherAttendanceRecord>(
        "SELECT ta.id, ta.teacher_id, u.full_name AS teacher_name, tp.employee_code,
                ta.attendance_date, ta.status, ta.remarks
         FROM teacher_attendance ta
         JOIN users u ON u.id = ta.teacher_id
         LEFT JOIN teacher_profiles tp ON tp.user_id = ta.teacher_id
         WHERE ($1::DATE IS NULL OR ta.attendance_date = $1)
         ORDER BY ta.attendance_date DESC, u.full_name",
    )
    .bind(filter.date)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(rows))
}

/// Admin or the teacher themselves can view a specific teacher's attendance history.
pub async fn teacher_attendance_by_id(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(teacher_id): Path<Uuid>,
) -> Result<Json<Vec<TeacherAttendanceRecord>>, AppError> {
    if auth.role != Role::Admin && !(auth.role == Role::Teacher && auth.user_id == teacher_id) {
        return Err(AppError::Forbidden(
            "Not authorized to view this teacher's attendance".to_string(),
        ));
    }

    let rows = sqlx::query_as::<_, TeacherAttendanceRecord>(
        "SELECT ta.id, ta.teacher_id, u.full_name AS teacher_name, tp.employee_code,
                ta.attendance_date, ta.status, ta.remarks
         FROM teacher_attendance ta
         JOIN users u ON u.id = ta.teacher_id
         LEFT JOIN teacher_profiles tp ON tp.user_id = ta.teacher_id
         WHERE ta.teacher_id = $1
         ORDER BY ta.attendance_date DESC LIMIT 60",
    )
    .bind(teacher_id)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(rows))
}

/// Admin marks a student fee invoice as paid.
pub async fn mark_fee_paid(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(invoice_id): Path<Uuid>,
) -> Result<Json<FeeInvoice>, AppError> {
    auth.require_any(&[Role::Admin])?;
    let updated = sqlx::query_as::<_, FeeInvoice>(
        "UPDATE fee_invoices
         SET status = 'paid', paid_at = COALESCE(paid_at, NOW())
         WHERE id = $1
         RETURNING id, student_id, title, amount_paise, due_date, status, paid_at",
    )
    .bind(invoice_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Fee invoice not found".to_string()))?;

    Ok(Json(updated))
}
