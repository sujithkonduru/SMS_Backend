use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
};
use chrono::Months;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    auth::{AppState, AuthUser},
    error::AppError,
    models::Role,
};

use super::{
    models::{
        AcademicYear, AssignFeeRequest, ClassCollectionReportRow, CreateAcademicYearRequest,
        CreateConcessionRequest, CreateFeeCategoryRequest, CreateFeeStructureRequest,
        CreatePaymentOrderRequest, CreateRefundRequest, CreateSchoolRequest, FeeCategory,
        FeeConcession, FeeInstallment, FeePaymentRecord, FeeReceipt, FeeRefund, FeeStructure,
        FeeStructureDetail, FeeStructureItemView, GenerateInstallmentsRequest,
        OfflinePaymentRequest, PaymentGatewayOrder, PaymentResultResponse, PlanFeature, School,
        StudentFeeAccount, StudentFeeItemView, StudentFeeOverview, VerifyOnlinePaymentRequest,
    },
    services::{
        calculate_discount_paise, record_verified_payment_tx, require_school_plan,
        split_into_installments, verify_gateway_signature, write_audit_log,
    },
};

#[derive(Debug, Deserialize)]
pub struct SchoolFilter {
    pub school_id: Option<Uuid>,
}

async fn authorize_student_fee_view(
    state: &AppState,
    auth: &AuthUser,
    student_id: Uuid,
) -> Result<(), AppError> {
    match auth.role {
        Role::SuperAdmin | Role::Admin | Role::Accountant => Ok(()),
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
                    "Parents can only view fee accounts of linked children".to_string(),
                ))
            }
        }
        _ => Err(AppError::Forbidden(
            "Not authorized to view this student's fee account".to_string(),
        )),
    }
}

// --- Schools & Academic Years ---

pub async fn create_school(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<CreateSchoolRequest>,
) -> Result<(StatusCode, Json<School>), AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin])?;
    let plan = payload
        .subscription_plan
        .as_deref()
        .unwrap_or("orbit")
        .trim()
        .to_lowercase();
    if !matches!(plan.as_str(), "orbit" | "eclipse" | "galaxy") {
        return Err(AppError::BadRequest(
            "subscription_plan must be orbit, eclipse, or galaxy".to_string(),
        ));
    }

    let school = sqlx::query_as::<_, School>(
        "INSERT INTO schools (name, code, address, logo_url, subscription_plan)
         VALUES ($1, $2, $3, $4, $5)
         RETURNING id, name, code, address, logo_url, subscription_plan, is_active, created_at",
    )
    .bind(payload.name.trim())
    .bind(payload.code.trim().to_uppercase())
    .bind(payload.address.as_deref())
    .bind(payload.logo_url.as_deref())
    .bind(plan)
    .fetch_one(&state.db)
    .await?;

    Ok((StatusCode::CREATED, Json(school)))
}

pub async fn list_schools(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<Vec<School>>, AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin, Role::Accountant])?;
    let rows = sqlx::query_as::<_, School>(
        "SELECT id, name, code, address, logo_url, subscription_plan, is_active, created_at
         FROM schools ORDER BY created_at DESC",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows))
}

pub async fn create_academic_year(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<CreateAcademicYearRequest>,
) -> Result<(StatusCode, Json<AcademicYear>), AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin])?;
    let created = sqlx::query_as::<_, AcademicYear>(
        "INSERT INTO academic_years (school_id, label, start_date, end_date, is_active)
         VALUES ($1, $2, $3, $4, $5)
         RETURNING id, school_id, label, start_date, end_date, is_active",
    )
    .bind(payload.school_id)
    .bind(payload.label.trim())
    .bind(payload.start_date)
    .bind(payload.end_date)
    .bind(payload.is_active.unwrap_or(true))
    .fetch_one(&state.db)
    .await?;

    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn list_academic_years(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(filter): Query<SchoolFilter>,
) -> Result<Json<Vec<AcademicYear>>, AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin, Role::Accountant])?;
    let rows = sqlx::query_as::<_, AcademicYear>(
        "SELECT id, school_id, label, start_date, end_date, is_active
         FROM academic_years
         WHERE ($1::UUID IS NULL OR school_id = $1)
         ORDER BY start_date DESC",
    )
    .bind(filter.school_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows))
}

// --- Fee Categories ---

pub async fn create_fee_category(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<CreateFeeCategoryRequest>,
) -> Result<(StatusCode, Json<FeeCategory>), AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin])?;
    require_school_plan(&state.db, payload.school_id, PlanFeature::BasicFees).await?;

    let created = sqlx::query_as::<_, FeeCategory>(
        "INSERT INTO fee_categories (school_id, name, description, is_recurring, is_mandatory, frequency, installment_eligible, refundable)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         RETURNING id, school_id, name, description, is_recurring, is_mandatory, frequency, installment_eligible, refundable",
    )
    .bind(payload.school_id)
    .bind(payload.name.trim())
    .bind(payload.description.as_deref())
    .bind(payload.is_recurring.unwrap_or(false))
    .bind(payload.is_mandatory.unwrap_or(true))
    .bind(payload.frequency.as_deref().unwrap_or("annual"))
    .bind(payload.installment_eligible.unwrap_or(true))
    .bind(payload.refundable.unwrap_or(false))
    .fetch_one(&state.db)
    .await?;

    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn list_fee_categories(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(filter): Query<SchoolFilter>,
) -> Result<Json<Vec<FeeCategory>>, AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin, Role::Accountant])?;
    let rows = sqlx::query_as::<_, FeeCategory>(
        "SELECT id, school_id, name, description, is_recurring, is_mandatory, frequency, installment_eligible, refundable
         FROM fee_categories
         WHERE ($1::UUID IS NULL OR school_id = $1)
         ORDER BY name",
    )
    .bind(filter.school_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows))
}

// --- Fee Structures ---

pub async fn create_fee_structure(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<CreateFeeStructureRequest>,
) -> Result<(StatusCode, Json<FeeStructureDetail>), AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin])?;
    require_school_plan(&state.db, payload.school_id, PlanFeature::BasicFees).await?;

    if payload.items.is_empty() {
        return Err(AppError::BadRequest(
            "Fee structure must contain at least one fee item".to_string(),
        ));
    }

    let mut tx = state.db.begin().await?;
    let structure = sqlx::query_as::<_, FeeStructure>(
        "INSERT INTO fee_structures (school_id, academic_year_id, class_id, name, student_category, created_by)
         VALUES ($1, $2, $3, $4, $5, $6)
         RETURNING id, school_id, academic_year_id, class_id, name, student_category, status, created_at",
    )
    .bind(payload.school_id)
    .bind(payload.academic_year_id)
    .bind(payload.class_id)
    .bind(payload.name.trim())
    .bind(payload.student_category.as_deref().unwrap_or("regular"))
    .bind(auth.user_id)
    .fetch_one(&mut *tx)
    .await?;

    for item in &payload.items {
        sqlx::query(
            "INSERT INTO fee_structure_items
                (fee_structure_id, category_id, amount_paise, due_date, late_fee_type, late_fee_value, grace_period_days, max_late_fee_paise)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(structure.id)
        .bind(item.category_id)
        .bind(item.amount_paise)
        .bind(item.due_date)
        .bind(item.late_fee_type.as_deref().unwrap_or("none"))
        .bind(item.late_fee_value.unwrap_or(0))
        .bind(item.grace_period_days.unwrap_or(0))
        .bind(item.max_late_fee_paise.unwrap_or(0))
        .execute(&mut *tx)
        .await?;
    }

    write_audit_log(
        &mut tx,
        Some(payload.school_id),
        Some(auth.user_id),
        "fee_structure_created",
        "fee_structure",
        structure.id,
        json!({ "name": structure.name, "item_count": payload.items.len() }),
    )
    .await?;

    tx.commit().await?;
    get_fee_structure(State(state), auth, Path(structure.id))
        .await
        .map(|Json(detail)| (StatusCode::CREATED, Json(detail)))
}

pub async fn list_fee_structures(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(filter): Query<SchoolFilter>,
) -> Result<Json<Vec<FeeStructure>>, AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin, Role::Accountant])?;
    let rows = sqlx::query_as::<_, FeeStructure>(
        "SELECT id, school_id, academic_year_id, class_id, name, student_category, status, created_at
         FROM fee_structures
         WHERE ($1::UUID IS NULL OR school_id = $1) AND status != 'archived'
         ORDER BY created_at DESC",
    )
    .bind(filter.school_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows))
}

pub async fn get_fee_structure(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<Json<FeeStructureDetail>, AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin, Role::Accountant])?;
    let structure = sqlx::query_as::<_, FeeStructure>(
        "SELECT id, school_id, academic_year_id, class_id, name, student_category, status, created_at
         FROM fee_structures WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Fee structure not found".to_string()))?;

    let items = sqlx::query_as::<_, FeeStructureItemView>(
        "SELECT i.id, i.category_id, c.name AS category_name, i.amount_paise,
                i.due_date, i.late_fee_type, i.late_fee_value, i.grace_period_days, i.max_late_fee_paise
         FROM fee_structure_items i
         JOIN fee_categories c ON c.id = i.category_id
         WHERE i.fee_structure_id = $1
         ORDER BY c.name",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;

    let total_paise: i64 = items.iter().map(|i| i.amount_paise).sum();
    Ok(Json(FeeStructureDetail {
        structure,
        items,
        total_paise,
    }))
}

#[derive(Debug, Deserialize)]
pub struct UpdateFeeStructureRequest {
    pub name: Option<String>,
    pub status: Option<String>,
}

pub async fn update_fee_structure(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
    Json(payload): Json<UpdateFeeStructureRequest>,
) -> Result<Json<FeeStructure>, AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin])?;
    let updated = sqlx::query_as::<_, FeeStructure>(
        "UPDATE fee_structures
         SET name = COALESCE($1, name),
             status = COALESCE($2, status),
             updated_at = NOW()
         WHERE id = $3
         RETURNING id, school_id, academic_year_id, class_id, name, student_category, status, created_at",
    )
    .bind(payload.name.as_deref())
    .bind(payload.status.as_deref())
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Fee structure not found".to_string()))?;

    Ok(Json(updated))
}

pub async fn delete_fee_structure(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin])?;
    sqlx::query("UPDATE fee_structures SET status = 'archived', updated_at = NOW() WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// --- Student Fee Assignment & Installments ---

pub async fn assign_fees(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<AssignFeeRequest>,
) -> Result<(StatusCode, Json<Vec<StudentFeeAccount>>), AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin])?;
    require_school_plan(&state.db, payload.school_id, PlanFeature::BasicFees).await?;

    if payload.student_ids.is_empty() {
        return Err(AppError::BadRequest(
            "Provide at least one student_id to assign".to_string(),
        ));
    }

    let items = sqlx::query_as::<_, FeeStructureItemView>(
        "SELECT i.id, i.category_id, c.name AS category_name, i.amount_paise,
                i.due_date, i.late_fee_type, i.late_fee_value, i.grace_period_days, i.max_late_fee_paise
         FROM fee_structure_items i
         JOIN fee_categories c ON c.id = i.category_id
         WHERE i.fee_structure_id = $1",
    )
    .bind(payload.fee_structure_id)
    .fetch_all(&state.db)
    .await?;

    if items.is_empty() {
        return Err(AppError::NotFound(
            "Fee structure has no items or does not exist".to_string(),
        ));
    }

    let total_assigned: i64 = items.iter().map(|i| i.amount_paise).sum();
    let installment_count = payload.installment_count.unwrap_or(1);
    let first_due = payload
        .first_due_date
        .unwrap_or_else(|| chrono::Utc::now().date_naive());
    let split_amounts = split_into_installments(total_assigned, installment_count)?;

    let mut tx = state.db.begin().await?;
    let mut created_accounts = Vec::with_capacity(payload.student_ids.len());

    for student_id in &payload.student_ids {
        let account = sqlx::query_as::<_, StudentFeeAccount>(
            "INSERT INTO student_fee_accounts
                (school_id, student_id, academic_year_id, fee_structure_id, total_assigned_paise, total_payable_paise, outstanding_paise)
             VALUES ($1, $2, $3, $4, $5, $5, $5)
             RETURNING id, school_id, student_id, academic_year_id, fee_structure_id,
                       total_assigned_paise, total_concession_paise, total_payable_paise,
                       amount_paid_paise, outstanding_paise, status",
        )
        .bind(payload.school_id)
        .bind(student_id)
        .bind(payload.academic_year_id)
        .bind(payload.fee_structure_id)
        .bind(total_assigned)
        .fetch_one(&mut *tx)
        .await?;

        for item in &items {
            sqlx::query(
                "INSERT INTO student_fee_items (account_id, category_id, category_name, amount_paise, due_date)
                 VALUES ($1, $2, $3, $4, $5)",
            )
            .bind(account.id)
            .bind(item.category_id)
            .bind(&item.category_name)
            .bind(item.amount_paise)
            .bind(item.due_date)
            .execute(&mut *tx)
            .await?;
        }

        for (idx, inst_amt) in split_amounts.iter().enumerate() {
            let due_date = first_due
                .checked_add_months(Months::new((idx as u32) * 3))
                .unwrap_or(first_due);
            let title = if installment_count == 1 {
                "Annual Full Payment".to_string()
            } else {
                format!("Installment {}", idx + 1)
            };

            sqlx::query(
                "INSERT INTO fee_installments (account_id, installment_no, title, amount_paise, due_date)
                 VALUES ($1, $2, $3, $4, $5)",
            )
            .bind(account.id)
            .bind((idx + 1) as i32)
            .bind(title)
            .bind(inst_amt)
            .bind(due_date)
            .execute(&mut *tx)
            .await?;
        }

        created_accounts.push(account);
    }

    write_audit_log(
        &mut tx,
        Some(payload.school_id),
        Some(auth.user_id),
        "fees_assigned",
        "fee_structure",
        payload.fee_structure_id,
        json!({ "student_count": payload.student_ids.len(), "total_assigned_paise": total_assigned }),
    )
    .await?;

    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(created_accounts)))
}

pub async fn get_student_fee_overview(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(student_id): Path<Uuid>,
) -> Result<Json<Vec<StudentFeeOverview>>, AppError> {
    authorize_student_fee_view(&state, &auth, student_id).await?;

    let accounts = sqlx::query_as::<_, StudentFeeAccount>(
        "SELECT id, school_id, student_id, academic_year_id, fee_structure_id,
                total_assigned_paise, total_concession_paise, total_payable_paise,
                amount_paid_paise, outstanding_paise, status
         FROM student_fee_accounts WHERE student_id = $1
         ORDER BY created_at DESC",
    )
    .bind(student_id)
    .fetch_all(&state.db)
    .await?;

    let mut result = Vec::with_capacity(accounts.len());
    for account in accounts {
        let items = sqlx::query_as::<_, StudentFeeItemView>(
            "SELECT id, category_id, category_name, amount_paise, due_date
             FROM student_fee_items WHERE account_id = $1",
        )
        .bind(account.id)
        .fetch_all(&state.db)
        .await?;

        let installments = sqlx::query_as::<_, FeeInstallment>(
            "SELECT id, account_id, installment_no, title, amount_paise, paid_paise, late_fee_paise, due_date, status
             FROM fee_installments WHERE account_id = $1 ORDER BY installment_no ASC",
        )
        .bind(account.id)
        .fetch_all(&state.db)
        .await?;

        let concessions = sqlx::query_as::<_, FeeConcession>(
            "SELECT id, school_id, account_id, concession_type, discount_mode, discount_value,
                    calculated_discount_paise, reason, status, approved_at
             FROM fee_concessions WHERE account_id = $1 ORDER BY created_at DESC",
        )
        .bind(account.id)
        .fetch_all(&state.db)
        .await?;

        result.push(StudentFeeOverview {
            account,
            items,
            installments,
            concessions,
        });
    }

    Ok(Json(result))
}

pub async fn list_pending_fee_accounts(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(filter): Query<SchoolFilter>,
) -> Result<Json<Vec<StudentFeeAccount>>, AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin, Role::Accountant])?;
    let rows = sqlx::query_as::<_, StudentFeeAccount>(
        "SELECT id, school_id, student_id, academic_year_id, fee_structure_id,
                total_assigned_paise, total_concession_paise, total_payable_paise,
                amount_paid_paise, outstanding_paise, status
         FROM student_fee_accounts
         WHERE outstanding_paise > 0 AND ($1::UUID IS NULL OR school_id = $1)
         ORDER BY updated_at DESC",
    )
    .bind(filter.school_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows))
}

pub async fn fee_summary(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(filter): Query<SchoolFilter>,
) -> Result<Json<Value>, AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin, Role::Accountant])?;
    let (expected, collected, outstanding, fully_paid, pending_students): (i64, i64, i64, i64, i64) =
        sqlx::query_as(
            "SELECT COALESCE(SUM(total_payable_paise), 0)::BIGINT,
                    COALESCE(SUM(amount_paid_paise), 0)::BIGINT,
                    COALESCE(SUM(outstanding_paise), 0)::BIGINT,
                    COUNT(*) FILTER (WHERE status = 'paid'),
                    COUNT(*) FILTER (WHERE outstanding_paise > 0)
             FROM student_fee_accounts
             WHERE ($1::UUID IS NULL OR school_id = $1)",
        )
        .bind(filter.school_id)
        .fetch_one(&state.db)
        .await?;

    Ok(Json(json!({
        "total_expected_paise": expected,
        "total_collected_paise": collected,
        "total_outstanding_paise": outstanding,
        "fully_paid_students": fully_paid,
        "pending_students": pending_students
    })))
}

pub async fn replace_installments(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<GenerateInstallmentsRequest>,
) -> Result<Json<Vec<FeeInstallment>>, AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin])?;
    if payload.installments.is_empty() {
        return Err(AppError::BadRequest(
            "At least one installment is required".to_string(),
        ));
    }

    let account = sqlx::query_as::<_, StudentFeeAccount>(
        "SELECT id, school_id, student_id, academic_year_id, fee_structure_id,
                total_assigned_paise, total_concession_paise, total_payable_paise,
                amount_paid_paise, outstanding_paise, status
         FROM student_fee_accounts WHERE id = $1",
    )
    .bind(payload.account_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Student fee account not found".to_string()))?;

    let sum_paise: i64 = payload.installments.iter().map(|i| i.amount_paise).sum();
    if sum_paise != account.total_payable_paise {
        return Err(AppError::BadRequest(format!(
            "Installments sum ({sum_paise}) must match total_payable_paise ({})",
            account.total_payable_paise
        )));
    }

    let mut tx = state.db.begin().await?;
    sqlx::query("DELETE FROM fee_installments WHERE account_id = $1 AND paid_paise = 0")
        .bind(payload.account_id)
        .execute(&mut *tx)
        .await?;

    let mut created = Vec::with_capacity(payload.installments.len());
    for (idx, item) in payload.installments.iter().enumerate() {
        let row = sqlx::query_as::<_, FeeInstallment>(
            "INSERT INTO fee_installments (account_id, installment_no, title, amount_paise, due_date)
             VALUES ($1, $2, $3, $4, $5)
             RETURNING id, account_id, installment_no, title, amount_paise, paid_paise, late_fee_paise, due_date, status",
        )
        .bind(payload.account_id)
        .bind((idx + 1) as i32)
        .bind(item.title.trim())
        .bind(item.amount_paise)
        .bind(item.due_date)
        .fetch_one(&mut *tx)
        .await?;
        created.push(row);
    }

    tx.commit().await?;
    Ok(Json(created))
}

pub async fn get_student_installments(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(student_id): Path<Uuid>,
) -> Result<Json<Vec<FeeInstallment>>, AppError> {
    authorize_student_fee_view(&state, &auth, student_id).await?;
    let rows = sqlx::query_as::<_, FeeInstallment>(
        "SELECT i.id, i.account_id, i.installment_no, i.title, i.amount_paise,
                i.paid_paise, i.late_fee_paise, i.due_date, i.status
         FROM fee_installments i
         JOIN student_fee_accounts a ON a.id = i.account_id
         WHERE a.student_id = $1
         ORDER BY i.due_date ASC, i.installment_no ASC",
    )
    .bind(student_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows))
}

// --- Concessions & Approvals ---

pub async fn create_concession(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<CreateConcessionRequest>,
) -> Result<(StatusCode, Json<FeeConcession>), AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin, Role::Accountant])?;
    require_school_plan(&state.db, payload.school_id, PlanFeature::AdvancedConcessions).await?;

    let account = sqlx::query_as::<_, StudentFeeAccount>(
        "SELECT id, school_id, student_id, academic_year_id, fee_structure_id,
                total_assigned_paise, total_concession_paise, total_payable_paise,
                amount_paid_paise, outstanding_paise, status
         FROM student_fee_accounts WHERE id = $1 AND school_id = $2",
    )
    .bind(payload.account_id)
    .bind(payload.school_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Student fee account not found".to_string()))?;

    let discount = calculate_discount_paise(
        account.total_assigned_paise,
        &payload.discount_mode,
        payload.discount_value,
    )?;

    let created = sqlx::query_as::<_, FeeConcession>(
        "INSERT INTO fee_concessions
            (school_id, account_id, concession_type, discount_mode, discount_value, calculated_discount_paise, reason, requested_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         RETURNING id, school_id, account_id, concession_type, discount_mode, discount_value,
                   calculated_discount_paise, reason, status, approved_at",
    )
    .bind(payload.school_id)
    .bind(payload.account_id)
    .bind(payload.concession_type.trim().to_lowercase())
    .bind(payload.discount_mode.trim().to_lowercase())
    .bind(payload.discount_value)
    .bind(discount)
    .bind(payload.reason.trim())
    .bind(auth.user_id)
    .fetch_one(&state.db)
    .await?;

    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn list_concessions(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(filter): Query<SchoolFilter>,
) -> Result<Json<Vec<FeeConcession>>, AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin, Role::Accountant])?;
    let rows = sqlx::query_as::<_, FeeConcession>(
        "SELECT id, school_id, account_id, concession_type, discount_mode, discount_value,
                calculated_discount_paise, reason, status, approved_at
         FROM fee_concessions
         WHERE ($1::UUID IS NULL OR school_id = $1)
         ORDER BY created_at DESC",
    )
    .bind(filter.school_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows))
}

pub async fn approve_concession(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(concession_id): Path<Uuid>,
) -> Result<Json<FeeConcession>, AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin])?;

    let mut tx = state.db.begin().await?;
    let concession = sqlx::query_as::<_, FeeConcession>(
        "SELECT id, school_id, account_id, concession_type, discount_mode, discount_value,
                calculated_discount_paise, reason, status, approved_at
         FROM fee_concessions WHERE id = $1 FOR UPDATE",
    )
    .bind(concession_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Concession not found".to_string()))?;

    if concession.status == "approved" {
        return Err(AppError::Conflict("Concession already approved".to_string()));
    }

    let approved = sqlx::query_as::<_, FeeConcession>(
        "UPDATE fee_concessions
         SET status = 'approved', approved_by = $1, approved_at = NOW()
         WHERE id = $2
         RETURNING id, school_id, account_id, concession_type, discount_mode, discount_value,
                   calculated_discount_paise, reason, status, approved_at",
    )
    .bind(auth.user_id)
    .bind(concession_id)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query(
        "UPDATE student_fee_accounts
         SET total_concession_paise = LEAST(total_assigned_paise, total_concession_paise + $1),
             total_payable_paise = GREATEST(0, total_assigned_paise - LEAST(total_assigned_paise, total_concession_paise + $1)),
             outstanding_paise = GREATEST(0, (total_assigned_paise - LEAST(total_assigned_paise, total_concession_paise + $1)) - amount_paid_paise),
             updated_at = NOW()
         WHERE id = $2",
    )
    .bind(approved.calculated_discount_paise)
    .bind(approved.account_id)
    .execute(&mut *tx)
    .await?;

    write_audit_log(
        &mut tx,
        Some(approved.school_id),
        Some(auth.user_id),
        "concession_approved",
        "fee_concession",
        approved.id,
        json!({ "discount_paise": approved.calculated_discount_paise }),
    )
    .await?;

    tx.commit().await?;
    Ok(Json(approved))
}

// --- Payments (Online & Offline) ---

pub async fn create_payment_order(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<CreatePaymentOrderRequest>,
) -> Result<(StatusCode, Json<PaymentGatewayOrder>), AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin, Role::Accountant, Role::Parent])?;
    require_school_plan(&state.db, payload.school_id, PlanFeature::OnlinePayments).await?;

    // Idempotency check
    if let Some(existing) = sqlx::query_as::<_, PaymentGatewayOrder>(
        "SELECT id, school_id, account_id, installment_id, idempotency_key,
                gateway, gateway_order_id, amount_paise, currency, status
         FROM payment_gateway_orders WHERE idempotency_key = $1",
    )
    .bind(&payload.idempotency_key)
    .fetch_optional(&state.db)
    .await?
    {
        return Ok((StatusCode::OK, Json(existing)));
    }

    let gateway_order_id = format!("order_{}", &Uuid::new_v4().simple().to_string()[..14]);
    let order = sqlx::query_as::<_, PaymentGatewayOrder>(
        "INSERT INTO payment_gateway_orders
            (school_id, account_id, installment_id, idempotency_key, gateway, gateway_order_id, amount_paise, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         RETURNING id, school_id, account_id, installment_id, idempotency_key,
                   gateway, gateway_order_id, amount_paise, currency, status",
    )
    .bind(payload.school_id)
    .bind(payload.account_id)
    .bind(payload.installment_id)
    .bind(payload.idempotency_key.trim())
    .bind(payload.gateway.trim().to_lowercase())
    .bind(&gateway_order_id)
    .bind(payload.amount_paise)
    .bind(auth.user_id)
    .fetch_one(&state.db)
    .await?;

    Ok((StatusCode::CREATED, Json(order)))
}

pub async fn verify_online_payment(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<VerifyOnlinePaymentRequest>,
) -> Result<Json<PaymentResultResponse>, AppError> {
    let gateway_secret = std::env::var("PAYMENT_GATEWAY_SECRET")
        .unwrap_or_else(|_| state.jwt_secret.clone());

    if !verify_gateway_signature(
        &gateway_secret,
        &payload.gateway_order_id,
        &payload.gateway_payment_id,
        &payload.signature,
    ) {
        return Err(AppError::Unauthorized(
            "Invalid payment gateway signature".to_string(),
        ));
    }

    let mut tx = state.db.begin().await?;
    let order = sqlx::query_as::<_, PaymentGatewayOrder>(
        "SELECT id, school_id, account_id, installment_id, idempotency_key,
                gateway, gateway_order_id, amount_paise, currency, status
         FROM payment_gateway_orders WHERE gateway_order_id = $1 FOR UPDATE",
    )
    .bind(&payload.gateway_order_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Payment order not found".to_string()))?;

    if order.status == "paid" {
        return Err(AppError::Conflict(
            "Payment order already verified".to_string(),
        ));
    }

    sqlx::query("UPDATE payment_gateway_orders SET status = 'paid' WHERE id = $1")
        .bind(order.id)
        .execute(&mut *tx)
        .await?;

    let (payment, receipt, remaining_outstanding_paise) = record_verified_payment_tx(
        &mut tx,
        order.school_id,
        order.account_id,
        Some(order.id),
        order.amount_paise,
        payload.payment_mode.trim(),
        true,
        Some(payload.gateway_payment_id.trim()),
        Some("Online gateway verified payment"),
        auth.user_id,
    )
    .await?;

    tx.commit().await?;

    Ok(Json(PaymentResultResponse {
        payment,
        receipt,
        remaining_outstanding_paise,
    }))
}

pub async fn payment_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<VerifyOnlinePaymentRequest>,
) -> Result<Json<Value>, AppError> {
    let webhook_secret = std::env::var("PAYMENT_WEBHOOK_SECRET")
        .unwrap_or_else(|_| state.jwt_secret.clone());

    let sig = headers
        .get("x-gateway-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or(&payload.signature);

    if !verify_gateway_signature(
        &webhook_secret,
        &payload.gateway_order_id,
        &payload.gateway_payment_id,
        sig,
    ) {
        return Err(AppError::Unauthorized("Invalid webhook signature".to_string()));
    }

    Ok(Json(json!({ "received": true, "order_id": payload.gateway_order_id })))
}

pub async fn collect_offline_payment(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<OfflinePaymentRequest>,
) -> Result<(StatusCode, Json<PaymentResultResponse>), AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin, Role::Accountant])?;
    require_school_plan(&state.db, payload.school_id, PlanFeature::BasicFees).await?;

    let mode = payload.payment_mode.trim().to_lowercase();
    if !matches!(mode.as_str(), "cash" | "cheque" | "bank_transfer" | "upi") {
        return Err(AppError::BadRequest(
            "Offline payment_mode must be cash, cheque, bank_transfer, or upi".to_string(),
        ));
    }

    let mut tx = state.db.begin().await?;
    let (payment, receipt, remaining_outstanding_paise) = record_verified_payment_tx(
        &mut tx,
        payload.school_id,
        payload.account_id,
        None,
        payload.amount_paise,
        &mode,
        false,
        payload.transaction_ref.as_deref(),
        payload.remarks.as_deref(),
        auth.user_id,
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(PaymentResultResponse {
            payment,
            receipt,
            remaining_outstanding_paise,
        }),
    ))
}

pub async fn payment_history(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(filter): Query<SchoolFilter>,
) -> Result<Json<Vec<FeePaymentRecord>>, AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin, Role::Accountant])?;
    let rows = sqlx::query_as::<_, FeePaymentRecord>(
        "SELECT id, school_id, account_id, amount_paise, payment_mode, is_online, transaction_ref, status, remarks, paid_at
         FROM fee_payments
         WHERE ($1::UUID IS NULL OR school_id = $1)
         ORDER BY paid_at DESC LIMIT 100",
    )
    .bind(filter.school_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows))
}

// --- Receipts & Refunds ---

pub async fn get_receipt(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(receipt_id): Path<Uuid>,
) -> Result<Json<FeeReceipt>, AppError> {
    let receipt = sqlx::query_as::<_, FeeReceipt>(
        "SELECT id, school_id, payment_id, account_id, receipt_number,
                amount_paid_paise, remaining_balance_paise, issued_at
         FROM fee_receipts WHERE id = $1",
    )
    .bind(receipt_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Receipt not found".to_string()))?;

    let student_id: Uuid = sqlx::query_scalar("SELECT student_id FROM student_fee_accounts WHERE id = $1")
        .bind(receipt.account_id)
        .fetch_one(&state.db)
        .await?;
    authorize_student_fee_view(&state, &auth, student_id).await?;

    Ok(Json(receipt))
}

pub async fn get_student_receipts(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(student_id): Path<Uuid>,
) -> Result<Json<Vec<FeeReceipt>>, AppError> {
    authorize_student_fee_view(&state, &auth, student_id).await?;
    let rows = sqlx::query_as::<_, FeeReceipt>(
        "SELECT r.id, r.school_id, r.payment_id, r.account_id, r.receipt_number,
                r.amount_paid_paise, r.remaining_balance_paise, r.issued_at
         FROM fee_receipts r
         JOIN student_fee_accounts a ON a.id = r.account_id
         WHERE a.student_id = $1
         ORDER BY r.issued_at DESC",
    )
    .bind(student_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows))
}

pub async fn create_refund(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(payload): Json<CreateRefundRequest>,
) -> Result<(StatusCode, Json<FeeRefund>), AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin, Role::Accountant])?;
    let refund = sqlx::query_as::<_, FeeRefund>(
        "INSERT INTO fee_refunds (school_id, payment_id, amount_paise, reason, requested_by)
         VALUES ($1, $2, $3, $4, $5)
         RETURNING id, school_id, payment_id, amount_paise, reason, status, approved_at",
    )
    .bind(payload.school_id)
    .bind(payload.payment_id)
    .bind(payload.amount_paise)
    .bind(payload.reason.trim())
    .bind(auth.user_id)
    .fetch_one(&state.db)
    .await?;

    Ok((StatusCode::CREATED, Json(refund)))
}

pub async fn approve_refund(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(refund_id): Path<Uuid>,
) -> Result<Json<FeeRefund>, AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin])?;
    let mut tx = state.db.begin().await?;

    let refund = sqlx::query_as::<_, FeeRefund>(
        "UPDATE fee_refunds
         SET status = 'processed', approved_by = $1, approved_at = NOW()
         WHERE id = $2 AND status = 'pending'
         RETURNING id, school_id, payment_id, amount_paise, reason, status, approved_at",
    )
    .bind(auth.user_id)
    .bind(refund_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Pending refund not found".to_string()))?;

    let account_id: Uuid = sqlx::query_scalar(
        "UPDATE fee_payments SET status = 'refunded' WHERE id = $1 RETURNING account_id",
    )
    .bind(refund.payment_id)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query(
        "UPDATE student_fee_accounts
         SET amount_paid_paise = GREATEST(0, amount_paid_paise - $1),
             outstanding_paise = LEAST(total_payable_paise, outstanding_paise + $1),
             status = 'refunded',
             updated_at = NOW()
         WHERE id = $2",
    )
    .bind(refund.amount_paise)
    .bind(account_id)
    .execute(&mut *tx)
    .await?;

    write_audit_log(
        &mut tx,
        Some(refund.school_id),
        Some(auth.user_id),
        "refund_processed",
        "fee_refund",
        refund.id,
        json!({ "payment_id": refund.payment_id, "amount_paise": refund.amount_paise }),
    )
    .await?;

    tx.commit().await?;
    Ok(Json(refund))
}

// --- Financial Reports ---

pub async fn report_collection(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(filter): Query<SchoolFilter>,
) -> Result<Json<Value>, AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin, Role::Accountant])?;
    let (today_paise, month_paise, total_paise): (i64, i64, i64) = sqlx::query_as(
        "SELECT COALESCE(SUM(amount_paise) FILTER (WHERE paid_at::DATE = CURRENT_DATE), 0)::BIGINT,
                COALESCE(SUM(amount_paise) FILTER (WHERE DATE_TRUNC('month', paid_at) = DATE_TRUNC('month', NOW())), 0)::BIGINT,
                COALESCE(SUM(amount_paise), 0)::BIGINT
         FROM fee_payments
         WHERE status = 'verified' AND ($1::UUID IS NULL OR school_id = $1)",
    )
    .bind(filter.school_id)
    .fetch_one(&state.db)
    .await?;

    Ok(Json(json!({
        "today_collection_paise": today_paise,
        "monthly_collection_paise": month_paise,
        "total_collection_paise": total_paise
    })))
}

pub async fn report_outstanding(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(filter): Query<SchoolFilter>,
) -> Result<Json<Vec<StudentFeeAccount>>, AppError> {
    list_pending_fee_accounts(State(state), auth, Query(filter)).await
}

pub async fn report_class_wise(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(filter): Query<SchoolFilter>,
) -> Result<Json<Vec<ClassCollectionReportRow>>, AppError> {
    auth.require_any(&[Role::SuperAdmin, Role::Admin, Role::Accountant])?;
    let rows = sqlx::query_as::<_, ClassCollectionReportRow>(
        "SELECT CASE WHEN c.id IS NOT NULL THEN c.name || ' - ' || c.section ELSE 'Unassigned' END AS class_name,
                COUNT(a.id) AS total_students,
                COALESCE(SUM(a.total_payable_paise), 0)::BIGINT AS total_payable_paise,
                COALESCE(SUM(a.amount_paid_paise), 0)::BIGINT AS total_collected_paise,
                COALESCE(SUM(a.outstanding_paise), 0)::BIGINT AS total_outstanding_paise
         FROM student_fee_accounts a
         LEFT JOIN student_profiles sp ON sp.user_id = a.student_id
         LEFT JOIN classes c ON c.id = sp.class_id
         WHERE ($1::UUID IS NULL OR a.school_id = $1)
         GROUP BY c.id, c.name, c.section
         ORDER BY class_name",
    )
    .bind(filter.school_id)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(rows))
}
