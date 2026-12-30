use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SubscriptionPlan {
    Orbit,
    Eclipse,
    Galaxy,
}

impl SubscriptionPlan {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_lowercase().as_str() {
            "orbit" => Some(Self::Orbit),
            "eclipse" => Some(Self::Eclipse),
            "galaxy" => Some(Self::Galaxy),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Orbit => "orbit",
            Self::Eclipse => "eclipse",
            Self::Galaxy => "galaxy",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanFeature {
    BasicFees,
    OnlinePayments,
    AdvancedConcessions,
    ParentPayment,
    AutomatedReminders,
    AdvancedReports,
    ApprovalWorkflows,
    MultiBranchAnalytics,
}

// --- Schools & Academic Years ---

#[derive(Debug, Serialize, FromRow)]
pub struct School {
    pub id: Uuid,
    pub name: String,
    pub code: String,
    pub address: Option<String>,
    pub logo_url: Option<String>,
    pub subscription_plan: String,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct CreateSchoolRequest {
    pub name: String,
    pub code: String,
    pub address: Option<String>,
    pub logo_url: Option<String>,
    pub subscription_plan: Option<String>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct AcademicYear {
    pub id: Uuid,
    pub school_id: Uuid,
    pub label: String,
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
    pub is_active: bool,
}

#[derive(Debug, Deserialize)]
pub struct CreateAcademicYearRequest {
    pub school_id: Uuid,
    pub label: String,
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
    pub is_active: Option<bool>,
}

// --- Fee Categories & Structures ---

#[derive(Debug, Serialize, FromRow)]
pub struct FeeCategory {
    pub id: Uuid,
    pub school_id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub is_recurring: bool,
    pub is_mandatory: bool,
    pub frequency: String,
    pub installment_eligible: bool,
    pub refundable: bool,
}

#[derive(Debug, Deserialize)]
pub struct CreateFeeCategoryRequest {
    pub school_id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub is_recurring: Option<bool>,
    pub is_mandatory: Option<bool>,
    pub frequency: Option<String>,
    pub installment_eligible: Option<bool>,
    pub refundable: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct FeeStructureItemInput {
    pub category_id: Uuid,
    pub amount_paise: i64,
    pub due_date: Option<NaiveDate>,
    pub late_fee_type: Option<String>,
    pub late_fee_value: Option<i64>,
    pub grace_period_days: Option<i32>,
    pub max_late_fee_paise: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct CreateFeeStructureRequest {
    pub school_id: Uuid,
    pub academic_year_id: Uuid,
    pub class_id: Option<Uuid>,
    pub name: String,
    pub student_category: Option<String>,
    pub items: Vec<FeeStructureItemInput>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct FeeStructure {
    pub id: Uuid,
    pub school_id: Uuid,
    pub academic_year_id: Uuid,
    pub class_id: Option<Uuid>,
    pub name: String,
    pub student_category: Option<String>,
    pub status: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct FeeStructureItemView {
    pub id: Uuid,
    pub category_id: Uuid,
    pub category_name: String,
    pub amount_paise: i64,
    pub due_date: Option<NaiveDate>,
    pub late_fee_type: Option<String>,
    pub late_fee_value: i64,
    pub grace_period_days: i32,
    pub max_late_fee_paise: i64,
}

#[derive(Debug, Serialize)]
pub struct FeeStructureDetail {
    pub structure: FeeStructure,
    pub items: Vec<FeeStructureItemView>,
    pub total_paise: i64,
}

// --- Student Fee Accounts & Installments ---

#[derive(Debug, Deserialize)]
pub struct AssignFeeRequest {
    pub school_id: Uuid,
    pub academic_year_id: Uuid,
    pub fee_structure_id: Uuid,
    pub student_ids: Vec<Uuid>,
    pub installment_count: Option<usize>,
    pub first_due_date: Option<NaiveDate>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct StudentFeeAccount {
    pub id: Uuid,
    pub school_id: Uuid,
    pub student_id: Uuid,
    pub academic_year_id: Uuid,
    pub fee_structure_id: Option<Uuid>,
    pub total_assigned_paise: i64,
    pub total_concession_paise: i64,
    pub total_payable_paise: i64,
    pub amount_paid_paise: i64,
    pub outstanding_paise: i64,
    pub status: String,
}

#[derive(Debug, Serialize, FromRow)]
pub struct StudentFeeItemView {
    pub id: Uuid,
    pub category_id: Uuid,
    pub category_name: String,
    pub amount_paise: i64,
    pub due_date: Option<NaiveDate>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct FeeInstallment {
    pub id: Uuid,
    pub account_id: Uuid,
    pub installment_no: i32,
    pub title: String,
    pub amount_paise: i64,
    pub paid_paise: i64,
    pub late_fee_paise: i64,
    pub due_date: NaiveDate,
    pub status: String,
}

#[derive(Debug, Deserialize)]
pub struct GenerateInstallmentsRequest {
    pub account_id: Uuid,
    pub installments: Vec<CustomInstallmentInput>,
}

#[derive(Debug, Deserialize)]
pub struct CustomInstallmentInput {
    pub title: String,
    pub amount_paise: i64,
    pub due_date: NaiveDate,
}

#[derive(Debug, Serialize)]
pub struct StudentFeeOverview {
    pub account: StudentFeeAccount,
    pub items: Vec<StudentFeeItemView>,
    pub installments: Vec<FeeInstallment>,
    pub concessions: Vec<FeeConcession>,
}

// --- Concessions ---

#[derive(Debug, Deserialize)]
pub struct CreateConcessionRequest {
    pub school_id: Uuid,
    pub account_id: Uuid,
    pub concession_type: String,
    pub discount_mode: String,
    pub discount_value: i64,
    pub reason: String,
}

#[derive(Debug, Serialize, FromRow)]
pub struct FeeConcession {
    pub id: Uuid,
    pub school_id: Uuid,
    pub account_id: Uuid,
    pub concession_type: String,
    pub discount_mode: String,
    pub discount_value: i64,
    pub calculated_discount_paise: i64,
    pub reason: String,
    pub status: String,
    pub approved_at: Option<DateTime<Utc>>,
}

// --- Payments, Orders, Receipts, Refunds ---

#[derive(Debug, Deserialize)]
pub struct CreatePaymentOrderRequest {
    pub school_id: Uuid,
    pub account_id: Uuid,
    pub installment_id: Option<Uuid>,
    pub amount_paise: i64,
    pub gateway: String,
    pub idempotency_key: String,
}

#[derive(Debug, Serialize, FromRow)]
pub struct PaymentGatewayOrder {
    pub id: Uuid,
    pub school_id: Uuid,
    pub account_id: Uuid,
    pub installment_id: Option<Uuid>,
    pub idempotency_key: String,
    pub gateway: String,
    pub gateway_order_id: String,
    pub amount_paise: i64,
    pub currency: String,
    pub status: String,
}

#[derive(Debug, Deserialize)]
pub struct VerifyOnlinePaymentRequest {
    pub gateway_order_id: String,
    pub gateway_payment_id: String,
    pub signature: String,
    pub payment_mode: String,
}

#[derive(Debug, Deserialize)]
pub struct OfflinePaymentRequest {
    pub school_id: Uuid,
    pub account_id: Uuid,
    pub amount_paise: i64,
    pub payment_mode: String,
    pub transaction_ref: Option<String>,
    pub remarks: Option<String>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct FeePaymentRecord {
    pub id: Uuid,
    pub school_id: Uuid,
    pub account_id: Uuid,
    pub amount_paise: i64,
    pub payment_mode: String,
    pub is_online: bool,
    pub transaction_ref: Option<String>,
    pub status: String,
    pub remarks: Option<String>,
    pub paid_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct FeeReceipt {
    pub id: Uuid,
    pub school_id: Uuid,
    pub payment_id: Uuid,
    pub account_id: Uuid,
    pub receipt_number: String,
    pub amount_paid_paise: i64,
    pub remaining_balance_paise: i64,
    pub issued_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct PaymentResultResponse {
    pub payment: FeePaymentRecord,
    pub receipt: FeeReceipt,
    pub remaining_outstanding_paise: i64,
}

#[derive(Debug, Deserialize)]
pub struct CreateRefundRequest {
    pub school_id: Uuid,
    pub payment_id: Uuid,
    pub amount_paise: i64,
    pub reason: String,
}

#[derive(Debug, Serialize, FromRow)]
pub struct FeeRefund {
    pub id: Uuid,
    pub school_id: Uuid,
    pub payment_id: Uuid,
    pub amount_paise: i64,
    pub reason: String,
    pub status: String,
    pub approved_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct ClassCollectionReportRow {
    pub class_name: Option<String>,
    pub total_students: i64,
    pub total_payable_paise: i64,
    pub total_collected_paise: i64,
    pub total_outstanding_paise: i64,
}
