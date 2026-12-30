use hmac::{Hmac, Mac};
use sha2::Sha256;
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::error::AppError;

use super::models::{
    FeePaymentRecord, FeeReceipt, PlanFeature, StudentFeeAccount, SubscriptionPlan,
};

type HmacSha256 = Hmac<Sha256>;

/// Checks whether a subscription plan (Orbit, Eclipse, Galaxy) enables a given feature.
pub fn plan_supports_feature(plan: SubscriptionPlan, feature: PlanFeature) -> bool {
    match plan {
        SubscriptionPlan::Orbit => matches!(feature, PlanFeature::BasicFees),
        SubscriptionPlan::Eclipse => matches!(
            feature,
            PlanFeature::BasicFees
                | PlanFeature::OnlinePayments
                | PlanFeature::AdvancedConcessions
                | PlanFeature::ParentPayment
                | PlanFeature::AutomatedReminders
                | PlanFeature::AdvancedReports
        ),
        SubscriptionPlan::Galaxy => true,
    }
}

/// Enforces subscription plan feature access on the backend.
pub async fn require_school_plan(
    db: &PgPool,
    school_id: Uuid,
    feature: PlanFeature,
) -> Result<SubscriptionPlan, AppError> {
    let plan_str: Option<String> =
        sqlx::query_scalar("SELECT subscription_plan FROM schools WHERE id = $1 AND is_active = TRUE")
            .bind(school_id)
            .fetch_optional(db)
            .await?;

    let plan_str = plan_str
        .ok_or_else(|| AppError::NotFound("Active school not found".to_string()))?;
    let plan = SubscriptionPlan::parse(&plan_str)
        .ok_or_else(|| AppError::Internal(format!("Invalid school plan: {plan_str}")))?;

    if !plan_supports_feature(plan, feature) {
        return Err(AppError::Forbidden(format!(
            "Your school's '{}' plan does not include this feature. Please upgrade to Eclipse or Galaxy.",
            plan.as_str()
        )));
    }

    Ok(plan)
}

/// Integer-safe discount calculation (no floating-point arithmetic).
pub fn calculate_discount_paise(
    total_assigned_paise: i64,
    discount_mode: &str,
    discount_value: i64,
) -> Result<i64, AppError> {
    if total_assigned_paise < 0 || discount_value < 0 {
        return Err(AppError::BadRequest(
            "Amounts and discount values must be non-negative".to_string(),
        ));
    }

    let raw = match discount_mode.trim().to_lowercase().as_str() {
        "fixed" => discount_value,
        "percentage" => {
            if discount_value > 100 {
                return Err(AppError::BadRequest(
                    "Percentage discount cannot exceed 100%".to_string(),
                ));
            }
            (total_assigned_paise * discount_value) / 100
        }
        _ => {
            return Err(AppError::BadRequest(
                "discount_mode must be 'fixed' or 'percentage'".to_string(),
            ));
        }
    };

    Ok(raw.min(total_assigned_paise))
}

/// Splits an integer amount (in paise) into `count` installments so their exact sum equals `total_paise`.
pub fn split_into_installments(total_paise: i64, count: usize) -> Result<Vec<i64>, AppError> {
    if count == 0 || count > 12 {
        return Err(AppError::BadRequest(
            "Installment count must be between 1 and 12".to_string(),
        ));
    }
    if total_paise <= 0 {
        return Err(AppError::BadRequest(
            "Total payable amount must be positive to generate installments".to_string(),
        ));
    }

    let base = total_paise / (count as i64);
    let remainder = total_paise % (count as i64);

    let mut parts = Vec::with_capacity(count);
    for idx in 0..count {
        let extra = if (idx as i64) < remainder { 1 } else { 0 };
        parts.push(base + extra);
    }
    Ok(parts)
}

/// Verifies HMAC-SHA256 payment gateway signature (Razorpay/Cashfree style).
pub fn verify_gateway_signature(
    secret: &str,
    gateway_order_id: &str,
    gateway_payment_id: &str,
    provided_signature: &str,
) -> bool {
    let payload = format!("{gateway_order_id}|{gateway_payment_id}");
    let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(payload.as_bytes());
    let expected = hex::encode(mac.finalize().into_bytes());
    expected.eq_ignore_ascii_case(provided_signature.trim())
}

/// Records an immutable audit log entry inside an active transaction.
pub async fn write_audit_log(
    tx: &mut Transaction<'_, Postgres>,
    school_id: Option<Uuid>,
    actor_id: Option<Uuid>,
    action: &str,
    entity_type: &str,
    entity_id: Uuid,
    details: serde_json::Value,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO fee_audit_logs (school_id, actor_id, action, entity_type, entity_id, details)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(school_id)
    .bind(actor_id)
    .bind(action)
    .bind(entity_type)
    .bind(entity_id)
    .bind(details)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Allocates a verified payment across pending installments, updates account balances,
/// generates a unique receipt number, and logs the audit trail inside a single DB transaction.
#[allow(clippy::too_many_arguments)]
pub async fn record_verified_payment_tx(
    tx: &mut Transaction<'_, Postgres>,
    school_id: Uuid,
    account_id: Uuid,
    gateway_order_uuid: Option<Uuid>,
    amount_paise: i64,
    payment_mode: &str,
    is_online: bool,
    transaction_ref: Option<&str>,
    remarks: Option<&str>,
    actor_id: Uuid,
) -> Result<(FeePaymentRecord, FeeReceipt, i64), AppError> {
    if amount_paise <= 0 {
        return Err(AppError::BadRequest(
            "Payment amount must be greater than zero".to_string(),
        ));
    }

    let account = sqlx::query_as::<_, StudentFeeAccount>(
        "SELECT id, school_id, student_id, academic_year_id, fee_structure_id,
                total_assigned_paise, total_concession_paise, total_payable_paise,
                amount_paid_paise, outstanding_paise, status
         FROM student_fee_accounts
         WHERE id = $1 AND school_id = $2
         FOR UPDATE",
    )
    .bind(account_id)
    .bind(school_id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Student fee account not found".to_string()))?;

    if amount_paise > account.outstanding_paise {
        return Err(AppError::BadRequest(format!(
            "Payment ({amount_paise} paise) exceeds outstanding balance ({} paise)",
            account.outstanding_paise
        )));
    }

    let payment = sqlx::query_as::<_, FeePaymentRecord>(
        "INSERT INTO fee_payments
            (school_id, account_id, gateway_order_id, amount_paise, payment_mode, is_online, transaction_ref, status, remarks, collected_by, verified_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, 'verified', $8, $9, $9)
         RETURNING id, school_id, account_id, amount_paise, payment_mode, is_online, transaction_ref, status, remarks, paid_at",
    )
    .bind(school_id)
    .bind(account_id)
    .bind(gateway_order_uuid)
    .bind(amount_paise)
    .bind(payment_mode)
    .bind(is_online)
    .bind(transaction_ref)
    .bind(remarks)
    .bind(actor_id)
    .fetch_one(&mut **tx)
    .await?;

    // Allocate payment chronologically across unpaid installments
    let unpaid_installments: Vec<(Uuid, i64, i64)> = sqlx::query_as(
        "SELECT id, amount_paise, paid_paise
         FROM fee_installments
         WHERE account_id = $1 AND status != 'paid'
         ORDER BY installment_no ASC
         FOR UPDATE",
    )
    .bind(account_id)
    .fetch_all(&mut **tx)
    .await?;

    let mut remaining_to_allocate = amount_paise;
    for (inst_id, inst_amount, inst_paid) in unpaid_installments {
        if remaining_to_allocate <= 0 {
            break;
        }
        let inst_due = (inst_amount - inst_paid).max(0);
        if inst_due == 0 {
            continue;
        }
        let alloc = remaining_to_allocate.min(inst_due);
        let new_inst_paid = inst_paid + alloc;
        let new_inst_status = if new_inst_paid >= inst_amount {
            "paid"
        } else {
            "partially_paid"
        };

        sqlx::query(
            "UPDATE fee_installments SET paid_paise = $1, status = $2 WHERE id = $3",
        )
        .bind(new_inst_paid)
        .bind(new_inst_status)
        .bind(inst_id)
        .execute(&mut **tx)
        .await?;

        sqlx::query(
            "INSERT INTO payment_allocations (payment_id, installment_id, allocated_paise)
             VALUES ($1, $2, $3)",
        )
        .bind(payment.id)
        .bind(inst_id)
        .bind(alloc)
        .execute(&mut **tx)
        .await?;

        remaining_to_allocate -= alloc;
    }

    let new_paid = account.amount_paid_paise + amount_paise;
    let new_outstanding = (account.total_payable_paise - new_paid).max(0);
    let new_status = if new_outstanding == 0 {
        "paid"
    } else if new_paid > 0 {
        "partially_paid"
    } else {
        "pending"
    };

    sqlx::query(
        "UPDATE student_fee_accounts
         SET amount_paid_paise = $1, outstanding_paise = $2, status = $3, updated_at = NOW()
         WHERE id = $4",
    )
    .bind(new_paid)
    .bind(new_outstanding)
    .bind(new_status)
    .bind(account_id)
    .execute(&mut **tx)
    .await?;

    let seq_num: i64 = sqlx::query_scalar("SELECT nextval('fee_receipt_seq')")
        .fetch_one(&mut **tx)
        .await?;
    let receipt_number = format!("RCPT-{:06}", seq_num);

    let receipt = sqlx::query_as::<_, FeeReceipt>(
        "INSERT INTO fee_receipts (school_id, payment_id, account_id, receipt_number, amount_paid_paise, remaining_balance_paise)
         VALUES ($1, $2, $3, $4, $5, $6)
         RETURNING id, school_id, payment_id, account_id, receipt_number, amount_paid_paise, remaining_balance_paise, issued_at",
    )
    .bind(school_id)
    .bind(payment.id)
    .bind(account_id)
    .bind(&receipt_number)
    .bind(amount_paise)
    .bind(new_outstanding)
    .fetch_one(&mut **tx)
    .await?;

    write_audit_log(
        tx,
        Some(school_id),
        Some(actor_id),
        "payment_verified",
        "fee_payment",
        payment.id,
        serde_json::json!({
            "amount_paise": amount_paise,
            "payment_mode": payment_mode,
            "receipt_number": receipt_number,
            "remaining_outstanding_paise": new_outstanding
        }),
    )
    .await?;

    Ok((payment, receipt, new_outstanding))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discount_calculation_fixed_and_percentage() {
        assert_eq!(
            calculate_discount_paise(4_000_000, "fixed", 500_000).unwrap(),
            500_000
        );
        // Caps at total_assigned_paise
        assert_eq!(
            calculate_discount_paise(1_000_000, "fixed", 2_000_000).unwrap(),
            1_000_000
        );
        // 25% of ₹40,000 (4,000,000 paise) = ₹10,000 (1,000,000 paise)
        assert_eq!(
            calculate_discount_paise(4_000_000, "percentage", 25).unwrap(),
            1_000_000
        );
        assert!(calculate_discount_paise(4_000_000, "percentage", 110).is_err());
    }

    #[test]
    fn installment_splitting_is_exact_without_floats() {
        let parts = split_into_installments(100_001, 3).unwrap();
        assert_eq!(parts, vec![33_334, 33_334, 33_333]);
        assert_eq!(parts.iter().sum::<i64>(), 100_001);
    }

    #[test]
    fn subscription_plan_feature_gating() {
        assert!(plan_supports_feature(SubscriptionPlan::Orbit, PlanFeature::BasicFees));
        assert!(!plan_supports_feature(SubscriptionPlan::Orbit, PlanFeature::OnlinePayments));
        assert!(plan_supports_feature(SubscriptionPlan::Eclipse, PlanFeature::OnlinePayments));
        assert!(!plan_supports_feature(SubscriptionPlan::Eclipse, PlanFeature::ApprovalWorkflows));
        assert!(plan_supports_feature(SubscriptionPlan::Galaxy, PlanFeature::ApprovalWorkflows));
        assert!(plan_supports_feature(SubscriptionPlan::Galaxy, PlanFeature::MultiBranchAnalytics));
    }

    #[test]
    fn gateway_signature_verification() {
        let secret = "rzp_test_secret_123";
        let order_id = "order_ABC123";
        let payment_id = "pay_XYZ789";

        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{order_id}|{payment_id}").as_bytes());
        let valid_sig = hex::encode(mac.finalize().into_bytes());

        assert!(verify_gateway_signature(secret, order_id, payment_id, &valid_sig));
        assert!(!verify_gateway_signature(secret, order_id, payment_id, "tampered_signature"));
    }
}
