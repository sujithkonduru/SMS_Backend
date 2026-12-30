use axum::{Json, extract::State};
use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    auth::{AppState, AuthUser},
    error::AppError,
    models::{Announcement, ClassInfo, Role},
};

#[derive(Debug, Serialize, FromRow)]
pub struct AdminFeeDetail {
    pub invoice_id: Uuid,
    pub student_id: Uuid,
    pub student_name: String,
    pub admission_no: Option<String>,
    pub title: String,
    pub amount_paise: i64,
    pub due_date: NaiveDate,
    pub status: String,
    pub paid_at: Option<DateTime<Utc>>,
    pub parent_name: Option<String>,
    pub parent_phone: Option<String>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct AdminParentContact {
    pub parent_id: Uuid,
    pub full_name: String,
    pub email: String,
    pub phone: Option<String>,
    pub occupation: Option<String>,
    pub address: Option<String>,
    pub children_names: Vec<String>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct AdminTeacherSummary {
    pub teacher_id: Uuid,
    pub full_name: String,
    pub email: String,
    pub phone: Option<String>,
    pub employee_code: Option<String>,
    pub department: Option<String>,
    pub subject_specialization: Option<String>,
    pub today_attendance_status: Option<String>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct AdminStudentSummary {
    pub student_id: Uuid,
    pub full_name: String,
    pub email: String,
    pub phone: Option<String>,
    pub admission_no: Option<String>,
    pub class_name: Option<String>,
    pub roll_no: Option<i32>,
}

#[derive(Debug, Serialize)]
pub struct TeacherAttendanceSummaryToday {
    pub total_teachers: i64,
    pub present: i64,
    pub absent: i64,
    pub late: i64,
    pub on_leave: i64,
    pub unmarked: i64,
}

#[derive(Debug, Serialize)]
pub struct AdminDashboard {
    pub total_students: i64,
    pub total_teachers: i64,
    pub total_parents: i64,
    pub total_classes: i64,
    pub payments_received_count: i64,
    pub payments_received_paise: i64,
    pub pending_fee_invoices: i64,
    pub pending_fee_paise: i64,
    pub teacher_attendance_today: TeacherAttendanceSummaryToday,
    pub payments_received: Vec<AdminFeeDetail>,
    pub payments_due: Vec<AdminFeeDetail>,
    pub parents: Vec<AdminParentContact>,
    pub teachers: Vec<AdminTeacherSummary>,
    pub students: Vec<AdminStudentSummary>,
    pub classes: Vec<ClassInfo>,
    pub recent_announcements: Vec<Announcement>,
}

#[derive(Debug, Serialize)]
pub struct TeacherDashboard {
    pub assigned_classes: Vec<ClassInfo>,
    pub total_assigned_students: i64,
    pub attendance_marked_today: i64,
    pub recent_announcements: Vec<Announcement>,
}

#[derive(Debug, Serialize)]
pub struct StudentDashboard {
    pub admission_no: Option<String>,
    pub class_name: Option<String>,
    pub total_attendance_days: i64,
    pub present_days: i64,
    pub attendance_percentage: f64,
    pub pending_fee_paise: i64,
    pub recent_announcements: Vec<Announcement>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct ChildOverview {
    pub student_id: Uuid,
    pub full_name: String,
    pub admission_no: String,
    pub class_name: Option<String>,
    pub total_attendance_days: i64,
    pub present_days: i64,
    pub pending_fee_paise: i64,
}

#[derive(Debug, Serialize)]
pub struct ParentDashboard {
    pub children: Vec<ChildOverview>,
    pub recent_announcements: Vec<Announcement>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "role", rename_all = "lowercase")]
pub enum DashboardPayload {
    Admin(AdminDashboard),
    Teacher(TeacherDashboard),
    Student(StudentDashboard),
    Parent(ParentDashboard),
}

async fn fetch_announcements(
    db: &sqlx::PgPool,
    role: Role,
    user_id: Uuid,
) -> Result<Vec<Announcement>, AppError> {
    let rows = match role {
        Role::SuperAdmin | Role::Admin | Role::Accountant => {
            sqlx::query_as::<_, Announcement>(
                "SELECT a.id, a.title, a.body, a.target_role,
                        s.full_name AS sender_name, s.role AS sender_role,
                        a.recipient_user_id, r.full_name AS recipient_name,
                        a.created_at
                 FROM announcements a
                 LEFT JOIN users s ON s.id = a.created_by
                 LEFT JOIN users r ON r.id = a.recipient_user_id
                 ORDER BY a.created_at DESC
                 LIMIT 15",
            )
            .fetch_all(db)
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
                 WHERE a.target_role IN ('all', 'teacher') OR a.created_by = $1
                 ORDER BY a.created_at DESC
                 LIMIT 15",
            )
            .bind(user_id)
            .fetch_all(db)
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
                 WHERE a.target_role = 'all'
                    OR (a.target_role = $1 AND (a.recipient_user_id IS NULL OR a.recipient_user_id = $2))
                 ORDER BY a.created_at DESC
                 LIMIT 15",
            )
            .bind(role.as_str())
            .bind(user_id)
            .fetch_all(db)
            .await?
        }
    };
    Ok(rows)
}

async fn build_admin_dashboard(state: &AppState) -> Result<AdminDashboard, AppError> {
    let total_students: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE role = 'student' AND is_active = TRUE")
            .fetch_one(&state.db)
            .await?;
    let total_teachers: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE role = 'teacher' AND is_active = TRUE")
            .fetch_one(&state.db)
            .await?;
    let total_parents: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE role = 'parent' AND is_active = TRUE")
            .fetch_one(&state.db)
            .await?;
    let total_classes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM classes")
        .fetch_one(&state.db)
        .await?;

    let payments_received = sqlx::query_as::<_, AdminFeeDetail>(
        "SELECT fp.id AS invoice_id,
                sfa.student_id,
                stu.full_name AS student_name,
                sp.admission_no,
                COALESCE(fs.name, 'Fee Payment') || COALESCE(' (' || fr.receipt_number || ' · ' || fp.payment_mode || ')', ' (' || fp.payment_mode || ')') AS title,
                fp.amount_paise,
                fp.paid_at::DATE AS due_date,
                fp.status,
                fp.paid_at,
                par.full_name AS parent_name,
                par.phone AS parent_phone
         FROM fee_payments fp
         JOIN student_fee_accounts sfa ON sfa.id = fp.account_id
         LEFT JOIN fee_structures fs ON fs.id = sfa.fee_structure_id
         LEFT JOIN fee_receipts fr ON fr.payment_id = fp.id
         JOIN users stu ON stu.id = sfa.student_id
         LEFT JOIN student_profiles sp ON sp.user_id = sfa.student_id
         LEFT JOIN LATERAL (
             SELECT p.full_name, p.phone
             FROM parent_students ps
             JOIN users p ON p.id = ps.parent_id
             WHERE ps.student_id = sfa.student_id
             ORDER BY p.created_at
             LIMIT 1
         ) par ON TRUE
         WHERE fp.status = 'verified'

         UNION ALL

         SELECT f.id AS invoice_id,
                f.student_id,
                stu.full_name AS student_name,
                sp.admission_no,
                f.title,
                f.amount_paise,
                f.due_date,
                f.status,
                f.paid_at,
                par.full_name AS parent_name,
                par.phone AS parent_phone
         FROM fee_invoices f
         JOIN users stu ON stu.id = f.student_id
         LEFT JOIN student_profiles sp ON sp.user_id = f.student_id
         LEFT JOIN LATERAL (
             SELECT p.full_name, p.phone
             FROM parent_students ps
             JOIN users p ON p.id = ps.parent_id
             WHERE ps.student_id = f.student_id
             ORDER BY p.created_at
             LIMIT 1
         ) par ON TRUE
         WHERE f.status = 'paid'
         ORDER BY paid_at DESC NULLS LAST, due_date DESC",
    )
    .fetch_all(&state.db)
    .await?;

    let payments_due = sqlx::query_as::<_, AdminFeeDetail>(
        "SELECT sfa.id AS invoice_id,
                sfa.student_id,
                stu.full_name AS student_name,
                sp.admission_no,
                COALESCE(fs.name, 'Assigned Fee Balance') AS title,
                sfa.outstanding_paise AS amount_paise,
                COALESCE(
                    (SELECT MIN(fi.due_date) FROM fee_installments fi WHERE fi.account_id = sfa.id AND fi.status != 'paid'),
                    sfa.created_at::DATE
                ) AS due_date,
                sfa.status,
                NULL::TIMESTAMPTZ AS paid_at,
                par.full_name AS parent_name,
                par.phone AS parent_phone
         FROM student_fee_accounts sfa
         LEFT JOIN fee_structures fs ON fs.id = sfa.fee_structure_id
         JOIN users stu ON stu.id = sfa.student_id
         LEFT JOIN student_profiles sp ON sp.user_id = sfa.student_id
         LEFT JOIN LATERAL (
             SELECT p.full_name, p.phone
             FROM parent_students ps
             JOIN users p ON p.id = ps.parent_id
             WHERE ps.student_id = sfa.student_id
             ORDER BY p.created_at
             LIMIT 1
         ) par ON TRUE
         WHERE sfa.outstanding_paise > 0

         UNION ALL

         SELECT f.id AS invoice_id,
                f.student_id,
                stu.full_name AS student_name,
                sp.admission_no,
                f.title,
                f.amount_paise,
                f.due_date,
                f.status,
                f.paid_at,
                par.full_name AS parent_name,
                par.phone AS parent_phone
         FROM fee_invoices f
         JOIN users stu ON stu.id = f.student_id
         LEFT JOIN student_profiles sp ON sp.user_id = f.student_id
         LEFT JOIN LATERAL (
             SELECT p.full_name, p.phone
             FROM parent_students ps
             JOIN users p ON p.id = ps.parent_id
             WHERE ps.student_id = f.student_id
             ORDER BY p.created_at
             LIMIT 1
         ) par ON TRUE
         WHERE f.status != 'paid'
         ORDER BY due_date ASC",
    )
    .fetch_all(&state.db)
    .await?;

    let payments_received_count = payments_received.len() as i64;
    let payments_received_paise: i64 = payments_received.iter().map(|p| p.amount_paise).sum();
    let pending_fee_invoices = payments_due.len() as i64;
    let pending_fee_paise: i64 = payments_due.iter().map(|p| p.amount_paise).sum();

    let parents = sqlx::query_as::<_, AdminParentContact>(
        "SELECT u.id AS parent_id,
                u.full_name,
                u.email,
                u.phone,
                pp.occupation,
                pp.address,
                COALESCE(ARRAY_AGG(cu.full_name) FILTER (WHERE cu.full_name IS NOT NULL), '{}') AS children_names
         FROM users u
         LEFT JOIN parent_profiles pp ON pp.user_id = u.id
         LEFT JOIN parent_students ps ON ps.parent_id = u.id
         LEFT JOIN users cu ON cu.id = ps.student_id
         WHERE u.role = 'parent' AND u.is_active = TRUE
         GROUP BY u.id, pp.occupation, pp.address
         ORDER BY u.full_name",
    )
    .fetch_all(&state.db)
    .await?;

    let teachers = sqlx::query_as::<_, AdminTeacherSummary>(
        "SELECT u.id AS teacher_id,
                u.full_name,
                u.email,
                u.phone,
                tp.employee_code,
                tp.department,
                tp.subject_specialization,
                ta.status AS today_attendance_status
         FROM users u
         LEFT JOIN teacher_profiles tp ON tp.user_id = u.id
         LEFT JOIN teacher_attendance ta
                ON ta.teacher_id = u.id AND ta.attendance_date = CURRENT_DATE
         WHERE u.role = 'teacher' AND u.is_active = TRUE
         ORDER BY u.full_name",
    )
    .fetch_all(&state.db)
    .await?;

    let present = teachers
        .iter()
        .filter(|t| t.today_attendance_status.as_deref() == Some("present"))
        .count() as i64;
    let absent = teachers
        .iter()
        .filter(|t| t.today_attendance_status.as_deref() == Some("absent"))
        .count() as i64;
    let late = teachers
        .iter()
        .filter(|t| t.today_attendance_status.as_deref() == Some("late"))
        .count() as i64;
    let on_leave = teachers
        .iter()
        .filter(|t| t.today_attendance_status.as_deref() == Some("on_leave"))
        .count() as i64;
    let unmarked = total_teachers - (present + absent + late + on_leave);

    let students = sqlx::query_as::<_, AdminStudentSummary>(
        "SELECT u.id AS student_id,
                u.full_name,
                u.email,
                u.phone,
                sp.admission_no,
                CASE WHEN c.id IS NOT NULL THEN c.name || ' - ' || c.section ELSE NULL END AS class_name,
                sp.roll_no
         FROM users u
         LEFT JOIN student_profiles sp ON sp.user_id = u.id
         LEFT JOIN classes c ON c.id = sp.class_id
         WHERE u.role = 'student' AND u.is_active = TRUE
         ORDER BY u.full_name",
    )
    .fetch_all(&state.db)
    .await?;

    let classes = sqlx::query_as::<_, ClassInfo>(
        "SELECT id, name, section, academic_year, class_teacher_id
         FROM classes ORDER BY academic_year DESC, name, section",
    )
    .fetch_all(&state.db)
    .await?;

    let recent_announcements = fetch_announcements(&state.db, Role::Admin, Uuid::nil()).await?;

    Ok(AdminDashboard {
        total_students,
        total_teachers,
        total_parents,
        total_classes,
        payments_received_count,
        payments_received_paise,
        pending_fee_invoices,
        pending_fee_paise,
        teacher_attendance_today: TeacherAttendanceSummaryToday {
            total_teachers,
            present,
            absent,
            late,
            on_leave,
            unmarked: unmarked.max(0),
        },
        payments_received,
        payments_due,
        parents,
        teachers,
        students,
        classes,
        recent_announcements,
    })
}

async fn build_teacher_dashboard(
    state: &AppState,
    teacher_id: Uuid,
) -> Result<TeacherDashboard, AppError> {
    let assigned_classes = sqlx::query_as::<_, ClassInfo>(
        "SELECT id, name, section, academic_year, class_teacher_id
         FROM classes WHERE class_teacher_id = $1
         ORDER BY name, section",
    )
    .bind(teacher_id)
    .fetch_all(&state.db)
    .await?;

    let total_assigned_students: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM student_profiles sp
         JOIN classes c ON c.id = sp.class_id
         WHERE c.class_teacher_id = $1",
    )
    .bind(teacher_id)
    .fetch_one(&state.db)
    .await?;

    let attendance_marked_today: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM attendance
         WHERE marked_by = $1 AND attendance_date = CURRENT_DATE",
    )
    .bind(teacher_id)
    .fetch_one(&state.db)
    .await?;

    let recent_announcements = fetch_announcements(&state.db, Role::Teacher, teacher_id).await?;

    Ok(TeacherDashboard {
        assigned_classes,
        total_assigned_students,
        attendance_marked_today,
        recent_announcements,
    })
}

async fn build_student_dashboard(
    state: &AppState,
    student_id: Uuid,
) -> Result<StudentDashboard, AppError> {
    let info: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT sp.admission_no,
                CASE WHEN c.id IS NOT NULL THEN c.name || ' - ' || c.section ELSE NULL END
         FROM student_profiles sp
         LEFT JOIN classes c ON c.id = sp.class_id
         WHERE sp.user_id = $1",
    )
    .bind(student_id)
    .fetch_optional(&state.db)
    .await?;

    let total_attendance_days: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM attendance WHERE student_id = $1")
            .bind(student_id)
            .fetch_one(&state.db)
            .await?;

    let present_days: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM attendance WHERE student_id = $1 AND status IN ('present', 'late')",
    )
    .bind(student_id)
    .fetch_one(&state.db)
    .await?;

    let attendance_percentage = if total_attendance_days > 0 {
        ((present_days as f64 / total_attendance_days as f64) * 1000.0).round() / 10.0
    } else {
        100.0
    };

    let pending_fee_paise: i64 = sqlx::query_scalar(
        "SELECT (
            COALESCE((SELECT SUM(outstanding_paise) FROM student_fee_accounts WHERE student_id = $1), 0)
            + COALESCE((SELECT SUM(amount_paise) FROM fee_invoices WHERE student_id = $1 AND status != 'paid'), 0)
         )::BIGINT",
    )
    .bind(student_id)
    .fetch_one(&state.db)
    .await?;

    let recent_announcements = fetch_announcements(&state.db, Role::Student, student_id).await?;

    Ok(StudentDashboard {
        admission_no: info.as_ref().map(|i| i.0.clone()),
        class_name: info.and_then(|i| i.1),
        total_attendance_days,
        present_days,
        attendance_percentage,
        pending_fee_paise,
        recent_announcements,
    })
}

async fn build_parent_dashboard(
    state: &AppState,
    parent_id: Uuid,
) -> Result<ParentDashboard, AppError> {
    let children = sqlx::query_as::<_, ChildOverview>(
        "SELECT s.user_id AS student_id,
                u.full_name,
                s.admission_no,
                CASE WHEN c.id IS NOT NULL THEN c.name || ' - ' || c.section ELSE NULL END AS class_name,
                (SELECT COUNT(*) FROM attendance a WHERE a.student_id = s.user_id) AS total_attendance_days,
                (SELECT COUNT(*) FROM attendance a WHERE a.student_id = s.user_id AND a.status IN ('present', 'late')) AS present_days,
                (
                    COALESCE((SELECT SUM(sfa.outstanding_paise) FROM student_fee_accounts sfa WHERE sfa.student_id = s.user_id), 0)
                    + COALESCE((SELECT SUM(f.amount_paise) FROM fee_invoices f WHERE f.student_id = s.user_id AND f.status != 'paid'), 0)
                )::BIGINT AS pending_fee_paise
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

    let recent_announcements = fetch_announcements(&state.db, Role::Parent, parent_id).await?;

    Ok(ParentDashboard {
        children,
        recent_announcements,
    })
}

/// Unified dashboard endpoint that dispatches automatically based on the logged-in user's role.
pub async fn get_dashboard(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<DashboardPayload>, AppError> {
    let payload = match auth.role {
        Role::SuperAdmin | Role::Admin | Role::Accountant => {
            DashboardPayload::Admin(build_admin_dashboard(&state).await?)
        }
        Role::Teacher => {
            DashboardPayload::Teacher(build_teacher_dashboard(&state, auth.user_id).await?)
        }
        Role::Student => {
            DashboardPayload::Student(build_student_dashboard(&state, auth.user_id).await?)
        }
        Role::Parent => {
            DashboardPayload::Parent(build_parent_dashboard(&state, auth.user_id).await?)
        }
    };
    Ok(Json(payload))
}

pub async fn admin_dashboard(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<AdminDashboard>, AppError> {
    auth.require_any(&[Role::Admin])?;
    Ok(Json(build_admin_dashboard(&state).await?))
}

pub async fn teacher_dashboard(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<TeacherDashboard>, AppError> {
    auth.require_any(&[Role::Teacher, Role::Admin])?;
    Ok(Json(build_teacher_dashboard(&state, auth.user_id).await?))
}

pub async fn student_dashboard(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<StudentDashboard>, AppError> {
    auth.require_any(&[Role::Student])?;
    Ok(Json(build_student_dashboard(&state, auth.user_id).await?))
}

pub async fn parent_dashboard(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<ParentDashboard>, AppError> {
    auth.require_any(&[Role::Parent])?;
    Ok(Json(build_parent_dashboard(&state, auth.user_id).await?))
}
