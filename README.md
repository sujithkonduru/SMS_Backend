# Stackenzo School Management System (SMS) — Rust & PostgreSQL Backend

A modular, multi-tenant **School Management System** backend built with **Rust**, **Axum**, **SQLx**, and **PostgreSQL**. It provides role-based authentication (`super_admin`, `admin`, `accountant`, `teacher`, `student`, `parent`), role-specific dashboards and profiles, attendance tracking, scoped announcements, and a full **Fee Management Module** with **Orbit / Eclipse / Galaxy** subscription gating.

---

## 1. Tech Stack

- **Language & Runtime**: Rust (`edition = "2024"`), Tokio
- **Web Framework**: Axum `0.8`, Tower-HTTP (CORS & HTTP tracing)
- **Database**: PostgreSQL with SQLx `0.8` (runtime queries + automatic migrations)
- **Security**: Argon2 password hashing (`argon2`), JWT Bearer tokens (`jsonwebtoken`), HMAC-SHA256 payment gateway signature verification (`hmac`, `sha2`, `hex`)

---

## 2. Project Structure

```text
d:\Downloads\rust_learning\
├── .env.example
├── Cargo.toml
├── migrations/
│   ├── 0001_init_sms.sql              # Users, classes, profiles, attendance, legacy invoices, announcements
│   ├── 0002_teacher_attendance.sql    # Admin-managed teacher attendance
│   ├── 0003_announcements_details.sql # Individual (recipient_user_id) & role-scoped announcements
│   └── 0004_fee_management.sql        # Schools, plans, academic years, fee structures, installments,
│                                      # concessions, orders, payments, allocations, receipts, refunds, audit logs
└── src/
    ├── main.rs                        # App bootstrap, DB pool, migrations, router
    ├── config.rs                      # AppConfig from environment
    ├── error.rs                       # AppError -> HTTP status + JSON responses
    ├── auth.rs                        # Argon2, JWT, AuthUser extractor & RBAC
    ├── models.rs                      # Core SMS models & Role enum
    ├── handlers/
    │   ├── mod.rs
    │   ├── auth.rs                    # Login & user registration
    │   ├── dashboard.rs               # Unified & role-specific dashboards
    │   ├── profile.rs                 # Unified, parent, and role-specific profiles
    │   └── sms.rs                     # Health, classes, attendance, announcements, parent linking
    └── modules/
        ├── mod.rs
        └── fees/
            ├── mod.rs
            ├── models.rs              # SubscriptionPlan, PlanFeature & Fee DTOs
            ├── services.rs            # Plan gating, integer paise math, HMAC verify, payment allocation tx
            ├── handlers.rs            # Fee Management REST handlers
            └── routes.rs              # Fee Management Axum router
```

---

## 3. Setup & Running Locally

### Prerequisites
- Rust & Cargo (`1.85+` / `2024` edition)
- PostgreSQL (`14+`)

### Steps
1. **Create the PostgreSQL database**:
   ```sql
   CREATE DATABASE stackenzo_sms;
   ```
2. **Configure `.env`** (copy `.env.example` to `.env`):
   ```env
   DATABASE_URL=postgres://postgres:YOUR_PASSWORD@localhost:5432/stackenzo_sms
   JWT_SECRET=your-long-random-secret-key
   SERVER_ADDR=0.0.0.0:8080
   RUST_LOG=info,rust_learning=debug,sqlx=warn
   # Optional for online payment gateway verification:
   # PAYMENT_GATEWAY_SECRET=your-gateway-secret
   # PAYMENT_WEBHOOK_SECRET=your-webhook-secret
   ```
   > If your PostgreSQL password contains special characters (`@`, `#`, `$`, `%`, `/`), URL-encode them (e.g. `@` → `%40`).
3. **Run the server**:
   ```powershell
   cd d:\Downloads\rust_learning
   cargo run
   ```
   Migrations in `migrations/` run automatically on startup.

---

## 4. User Roles & Permissions

| Role | Value | Capabilities |
|---|---|---|
| Super Admin | `super_admin` | Manage schools/plans, full administrative & financial access |
| School Admin | `admin` | Register users, manage classes, teacher/student attendance, announcements, fee structures, approve concessions/refunds, full admin dashboard |
| Accountant | `accountant` | Collect offline fees, create online orders, view payment history, receipts, pending fees, and financial reports |
| Teacher | `teacher` | View assigned classes, mark student attendance, post announcements to `student` or `parent`, view own attendance & dashboard |
| Student | `student` | View own profile, dashboard, attendance, fees, installments, receipts, and student/main announcements |
| Parent | `parent` | View own profile with all linked children + fee totals, child attendance, fees, receipts, parent/main announcements, create online payment orders |

---

## 5. Subscription Plans (`Orbit`, `Eclipse`, `Galaxy`)

Enforced on the backend in `src/modules/fees/services.rs`:

- **Orbit**: `BasicFees` (fee categories, class-wise structures, student assignment, installments, offline collection, automatic receipts, basic reports).
- **Eclipse**: Everything in Orbit + `OnlinePayments`, `AdvancedConcessions`, `ParentPayment`, `AutomatedReminders`, `AdvancedReports`.
- **Galaxy**: Everything in Eclipse + `ApprovalWorkflows`, `MultiBranchAnalytics`.

---

## 6. API Endpoints Reference

All protected routes require `Authorization: Bearer <JWT_TOKEN>`.

### Health & Authentication
| Method | Endpoint | Access | Description |
|---|---|---|---|
| `GET` | `/api/health` | Public | Database ping & service status |
| `POST` | `/api/auth/login` | Public | Login (`email`, `password`, optional `expected_role`) |
| `POST` | `/api/auth/register` | Bootstrap / Admin | First user bootstraps `admin`; subsequent registrations require Admin JWT |

### Dashboards & Profiles
| Method | Endpoint | Access | Description |
|---|---|---|---|
| `GET` | `/api/dashboard` | Authenticated | Auto-dispatches dashboard by logged-in role |
| `GET` | `/api/dashboard/admin` | Admin | Counts, payments received & due, parent contacts, teacher attendance, students, classes, announcements |
| `GET` | `/api/dashboard/teacher` | Teacher / Admin | Assigned classes, student count, today's marked attendance, announcements |
| `GET` | `/api/dashboard/student` | Student | Admission no, class, attendance %, pending fee total, announcements |
| `GET` | `/api/dashboard/parent` | Parent | Linked children with attendance & pending fee totals, announcements |
| `GET` | `/api/profile` | Authenticated | Unified user + role-specific profile details |
| `PUT` | `/api/profile` | Authenticated | Update allowed profile fields |
| `GET` | `/api/profile/parent` | Parent | Full parent profile, all linked students, and fee totals (`total`, `paid`, `remaining`) |
| `GET` | `/api/profile/parent/{parent_id}` | Admin / Self | Fetch specific parent profile with linked children & fee breakdown |

### Classes, Attendance, Parents & Announcements
| Method | Endpoint | Access | Description |
|---|---|---|---|
| `GET` / `POST` | `/api/classes` | Admin / Teacher (`GET`), Admin (`POST`) | List or create classes |
| `POST` | `/api/attendance` | Teacher / Admin | Mark or update student attendance |
| `GET` | `/api/attendance/student/{student_id}` | Admin / Teacher / Self / Linked Parent | Student attendance history |
| `GET` / `POST` | `/api/attendance/teacher` | Admin | List (`?date=YYYY-MM-DD`) or mark teacher attendance |
| `GET` | `/api/attendance/teacher/{teacher_id}` | Admin / Self | Specific teacher attendance history |
| `POST` | `/api/parents/link` | Admin | Link a parent account to a student |
| `GET` | `/api/announcements` | Authenticated | Role-scoped & individual announcements (`?target_role=`) |
| `POST` | `/api/announcements` | Admin / Teacher | Admin: `all`, `teacher`, `parent`, `student`, `admin`; Teacher: `student`, `parent` (optional `recipient_user_id`) |

### Fee Management Module
| Method | Endpoint | Access | Description |
|---|---|---|---|
| `GET` / `POST` | `/api/schools` | SuperAdmin / Admin / Accountant (`GET`) | List or create tenant schools with `subscription_plan` |
| `GET` / `POST` | `/api/academic-years` | SuperAdmin / Admin / Accountant (`GET`) | List or create academic years |
| `GET` / `POST` | `/api/fees/categories` | SuperAdmin / Admin / Accountant (`GET`) | List or create custom fee categories |
| `GET` / `POST` | `/api/fees/structures` | SuperAdmin / Admin / Accountant (`GET`) | List or create class-wise fee structures |
| `GET` / `PUT` / `DELETE` | `/api/fees/structures/{id}` | Admin / Accountant (`GET`) | View, update, or archive fee structure template |
| `POST` | `/api/fees/assign` | SuperAdmin / Admin | Bulk or individual student fee assignment + installments |
| `GET` | `/api/fees/accounts/student/{student_id}` | Admin / Accountant / Self / Linked Parent | Full student fee account, items, installments & concessions |
| `GET` | `/api/fees/pending` | SuperAdmin / Admin / Accountant | List student accounts with `outstanding_paise > 0` |
| `GET` | `/api/fees/summary` | SuperAdmin / Admin / Accountant | Expected, collected, outstanding, paid & pending student counts |
| `POST` | `/api/fees/installments` | SuperAdmin / Admin | Replace unpaid installment schedule for an account |
| `GET` | `/api/fees/installments/{student_id}` | Admin / Accountant / Self / Linked Parent | View student's installment schedule |
| `GET` / `POST` | `/api/fees/concessions` | SuperAdmin / Admin / Accountant | List or request concessions (`fixed` or `percentage`) |
| `PUT` / `POST` | `/api/fees/concessions/{id}/approve` | SuperAdmin / Admin | Approve concession & recalculate payable/outstanding balance |
| `POST` | `/api/payments/create-order` | Admin / Accountant / Parent | Idempotent online payment order (`Eclipse`/`Galaxy`) |
| `POST` | `/api/payments/verify` | Authenticated | HMAC-SHA256 signature verification, atomic allocation & receipt |
| `POST` | `/api/payments/webhook` | Gateway Webhook | Signature-authenticated payment webhook |
| `POST` | `/api/payments/offline` | SuperAdmin / Admin / Accountant | Record offline payment (`cash`, `cheque`, `bank_transfer`, `upi`) + receipt |
| `GET` | `/api/payments/history` | SuperAdmin / Admin / Accountant | Recent payment transactions |
| `GET` | `/api/receipts/{receipt_id}` | Authorized Viewer | Fetch payment receipt |
| `GET` | `/api/receipts/student/{student_id}` | Authorized Viewer | List all receipts for a student |
| `POST` | `/api/fees/refunds` | SuperAdmin / Admin / Accountant | Request a payment refund/reversal |
| `PUT` / `POST` | `/api/fees/refunds/{id}/approve` | SuperAdmin / Admin | Approve & process refund without deleting payment history |
| `GET` | `/api/fees/reports/collection` | SuperAdmin / Admin / Accountant | Today, monthly & total verified collection totals |
| `GET` | `/api/fees/reports/outstanding` | SuperAdmin / Admin / Accountant | Outstanding student accounts report |
| `GET` | `/api/fees/reports/class-wise` | SuperAdmin / Admin / Accountant | Class-wise payable, collected & outstanding breakdown |

*(Legacy invoice endpoints `/api/fees`, `/api/fees/{invoice_id}/pay`, and `/api/fees/student/{student_id}` remain active for backward compatibility.)*

---

## 7. Running Tests

```powershell
cd d:\Downloads\rust_learning
cargo test
```

Includes unit tests for Argon2 password hashing, JWT round-trips, integer-safe discount calculations, exact installment splitting, Orbit/Eclipse/Galaxy plan gating, and HMAC-SHA256 gateway signature verification.
#   S M S _ B a c k e n d  
 