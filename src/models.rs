use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    SuperAdmin,
    Admin,
    Accountant,
    Teacher,
    Student,
    Parent,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::SuperAdmin => "super_admin",
            Role::Admin => "admin",
            Role::Accountant => "accountant",
            Role::Teacher => "teacher",
            Role::Student => "student",
            Role::Parent => "parent",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_lowercase().as_str() {
            "super_admin" | "superadmin" => Some(Role::SuperAdmin),
            "admin" => Some(Role::Admin),
            "accountant" | "cashier" => Some(Role::Accountant),
            "teacher" => Some(Role::Teacher),
            "student" => Some(Role::Student),
            "parent" => Some(Role::Parent),
            _ => None,
        }
    }
}

#[derive(Debug, Serialize, FromRow)]
pub struct UserRow {
    pub id: Uuid,
    pub email: String,
    #[serde(skip_serializing)]
    pub password_hash: String,
    pub full_name: String,
    pub role: String,
    pub phone: Option<String>,
    pub avatar_url: Option<String>,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct UserPublic {
    pub id: Uuid,
    pub email: String,
    pub full_name: String,
    pub role: Role,
    pub phone: Option<String>,
    pub avatar_url: Option<String>,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
}

impl TryFrom<UserRow> for UserPublic {
    type Error = String;

    fn try_from(row: UserRow) -> Result<Self, Self::Error> {
        let role = Role::parse(&row.role)
            .ok_or_else(|| format!("Invalid stored role: {}", row.role))?;
        Ok(Self {
            id: row.id,
            email: row.email,
            full_name: row.full_name,
            role,
            phone: row.phone,
            avatar_url: row.avatar_url,
            is_active: row.is_active,
            created_at: row.created_at,
        })
    }
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
    /// Optional role check when the frontend has separate login tabs (Admin / Teacher / Student / Parent)
    pub expected_role: Option<Role>,
}

#[derive(Debug, Serialize)]
pub struct AuthResponse {
    pub token: String,
    pub user: UserPublic,
}

#[derive(Debug, Deserialize)]
pub struct RegisterUserRequest {
    pub email: String,
    pub password: String,
    pub full_name: String,
    pub role: Role,
    pub phone: Option<String>,
    // Optional teacher profile fields
    pub employee_code: Option<String>,
    pub department: Option<String>,
    pub subject_specialization: Option<String>,
    pub qualification: Option<String>,
    // Optional student profile fields
    pub admission_no: Option<String>,
    pub class_id: Option<Uuid>,
    pub roll_no: Option<i32>,
    pub date_of_birth: Option<NaiveDate>,
    // Optional parent/student address & occupation
    pub occupation: Option<String>,
    pub address: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateProfileRequest {
    pub full_name: Option<String>,
    pub phone: Option<String>,
    pub avatar_url: Option<String>,
    // Role-specific editable fields
    pub qualification: Option<String>,
    pub occupation: Option<String>,
    pub address: Option<String>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct TeacherProfile {
    pub user_id: Uuid,
    pub employee_code: String,
    pub department: String,
    pub subject_specialization: String,
    pub qualification: Option<String>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct StudentProfile {
    pub user_id: Uuid,
    pub admission_no: String,
    pub class_id: Option<Uuid>,
    pub roll_no: Option<i32>,
    pub date_of_birth: Option<NaiveDate>,
    pub address: Option<String>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct ParentProfile {
    pub user_id: Uuid,
    pub occupation: Option<String>,
    pub address: Option<String>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct LinkedChildSummary {
    pub student_id: Uuid,
    pub full_name: String,
    pub email: String,
    pub phone: Option<String>,
    pub admission_no: String,
    pub class_name: Option<String>,
    pub section: Option<String>,
    pub academic_year: Option<String>,
    pub roll_no: Option<i32>,
    pub date_of_birth: Option<NaiveDate>,
    pub address: Option<String>,
    pub relationship: String,
    pub total_fee_paise: i64,
    pub paid_fee_paise: i64,
    pub remaining_fee_paise: i64,
}

#[derive(Debug, Serialize)]
pub struct LinkedChildWithFees {
    #[serde(flatten)]
    pub student: LinkedChildSummary,
    pub fee_invoices: Vec<FeeInvoice>,
}

#[derive(Debug, Serialize)]
pub struct ParentFeeSummary {
    pub total_fee_paise: i64,
    pub paid_fee_paise: i64,
    pub remaining_fee_paise: i64,
}

#[derive(Debug, Serialize)]
#[serde(tag = "profile_type", rename_all = "lowercase")]
pub enum RoleProfileDetails {
    Admin {
        permissions: Vec<&'static str>,
    },
    Teacher {
        profile: Option<TeacherProfile>,
    },
    Student {
        profile: Option<StudentProfile>,
        class_name: Option<String>,
    },
    Parent {
        profile: Option<ParentProfile>,
        fee_summary: ParentFeeSummary,
        children: Vec<LinkedChildWithFees>,
    },
}

#[derive(Debug, Serialize)]
pub struct ProfileResponse {
    pub user: UserPublic,
    pub details: RoleProfileDetails,
}

#[derive(Debug, Serialize, FromRow)]
pub struct ClassInfo {
    pub id: Uuid,
    pub name: String,
    pub section: String,
    pub academic_year: String,
    pub class_teacher_id: Option<Uuid>,
}

#[derive(Debug, Deserialize)]
pub struct CreateClassRequest {
    pub name: String,
    pub section: String,
    pub academic_year: String,
    pub class_teacher_id: Option<Uuid>,
}

#[derive(Debug, Deserialize)]
pub struct MarkAttendanceRequest {
    pub student_id: Uuid,
    pub class_id: Option<Uuid>,
    pub attendance_date: NaiveDate,
    pub status: String,
    pub remarks: Option<String>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct AttendanceRecord {
    pub id: Uuid,
    pub student_id: Uuid,
    pub class_id: Option<Uuid>,
    pub attendance_date: NaiveDate,
    pub status: String,
    pub remarks: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateFeeInvoiceRequest {
    pub student_id: Uuid,
    pub title: String,
    pub amount_paise: i64,
    pub due_date: NaiveDate,
}

#[derive(Debug, Serialize, FromRow)]
pub struct FeeInvoice {
    pub id: Uuid,
    pub student_id: Uuid,
    pub title: String,
    pub amount_paise: i64,
    pub due_date: NaiveDate,
    pub status: String,
    pub paid_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize)]
pub struct CreateAnnouncementRequest {
    pub title: String,
    pub body: String,
    pub target_role: String,
    /// Optional specific parent or student user ID for an individual announcement
    pub recipient_user_id: Option<Uuid>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct Announcement {
    pub id: Uuid,
    pub title: String,
    pub body: String,
    pub target_role: String,
    pub sender_name: Option<String>,
    pub sender_role: Option<String>,
    pub recipient_user_id: Option<Uuid>,
    pub recipient_name: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct LinkParentStudentRequest {
    pub parent_id: Uuid,
    pub student_id: Uuid,
    pub relationship: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct MarkTeacherAttendanceRequest {
    pub teacher_id: Uuid,
    pub attendance_date: NaiveDate,
    pub status: String,
    pub remarks: Option<String>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct TeacherAttendanceRecord {
    pub id: Uuid,
    pub teacher_id: Uuid,
    pub teacher_name: String,
    pub employee_code: Option<String>,
    pub attendance_date: NaiveDate,
    pub status: String,
    pub remarks: Option<String>,
}
