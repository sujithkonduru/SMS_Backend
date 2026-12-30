-- Stackenzo School Management System: Complete Fee Management Module
-- Supports multi-tenant schools, Orbit/Eclipse/Galaxy plans, custom fee categories,
-- class-wise fee structures, student fee accounts, installments, concessions,
-- idempotent online/offline payments, receipts, refunds, reminders, and audit logs.

-- 1. Schools (Multi-tenant) & Subscription Plans
CREATE TABLE IF NOT EXISTS schools (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name TEXT NOT NULL,
    code TEXT NOT NULL UNIQUE,
    address TEXT,
    logo_url TEXT,
    subscription_plan TEXT NOT NULL CHECK (subscription_plan IN ('orbit', 'eclipse', 'galaxy')) DEFAULT 'orbit',
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Extend users with super_admin / accountant roles and school_id tenant identifier
ALTER TABLE users DROP CONSTRAINT IF EXISTS users_role_check;
ALTER TABLE users
    ADD CONSTRAINT users_role_check
    CHECK (role IN ('super_admin', 'admin', 'accountant', 'teacher', 'student', 'parent'));

ALTER TABLE users
    ADD COLUMN IF NOT EXISTS school_id UUID REFERENCES schools(id) ON DELETE SET NULL;

CREATE INDEX IF NOT EXISTS idx_users_school ON users(school_id);

-- 2. Academic Years
CREATE TABLE IF NOT EXISTS academic_years (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    school_id UUID NOT NULL REFERENCES schools(id) ON DELETE CASCADE,
    label TEXT NOT NULL,
    start_date DATE NOT NULL,
    end_date DATE NOT NULL,
    is_active BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (school_id, label)
);

-- 3. Configurable Fee Categories
CREATE TABLE IF NOT EXISTS fee_categories (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    school_id UUID NOT NULL REFERENCES schools(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    description TEXT,
    is_recurring BOOLEAN NOT NULL DEFAULT FALSE,
    is_mandatory BOOLEAN NOT NULL DEFAULT TRUE,
    frequency TEXT NOT NULL CHECK (frequency IN ('one_time', 'monthly', 'quarterly', 'annual')) DEFAULT 'annual',
    installment_eligible BOOLEAN NOT NULL DEFAULT TRUE,
    refundable BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (school_id, name)
);

-- 4. Class-wise Fee Structures
CREATE TABLE IF NOT EXISTS fee_structures (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    school_id UUID NOT NULL REFERENCES schools(id) ON DELETE CASCADE,
    academic_year_id UUID NOT NULL REFERENCES academic_years(id) ON DELETE CASCADE,
    class_id UUID REFERENCES classes(id) ON DELETE SET NULL,
    name TEXT NOT NULL,
    student_category TEXT DEFAULT 'regular',
    status TEXT NOT NULL CHECK (status IN ('draft', 'active', 'archived')) DEFAULT 'active',
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS fee_structure_items (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    fee_structure_id UUID NOT NULL REFERENCES fee_structures(id) ON DELETE CASCADE,
    category_id UUID NOT NULL REFERENCES fee_categories(id) ON DELETE RESTRICT,
    amount_paise BIGINT NOT NULL CHECK (amount_paise >= 0),
    due_date DATE,
    late_fee_type TEXT CHECK (late_fee_type IN ('none', 'fixed', 'percentage', 'daily')) DEFAULT 'none',
    late_fee_value BIGINT NOT NULL DEFAULT 0 CHECK (late_fee_value >= 0),
    grace_period_days INTEGER NOT NULL DEFAULT 0,
    max_late_fee_paise BIGINT NOT NULL DEFAULT 0
);

-- 5. Student Fee Accounts (Snapshot isolated from template edits)
CREATE TABLE IF NOT EXISTS student_fee_accounts (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    school_id UUID NOT NULL REFERENCES schools(id) ON DELETE CASCADE,
    student_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    academic_year_id UUID NOT NULL REFERENCES academic_years(id) ON DELETE CASCADE,
    fee_structure_id UUID REFERENCES fee_structures(id) ON DELETE SET NULL,
    total_assigned_paise BIGINT NOT NULL DEFAULT 0 CHECK (total_assigned_paise >= 0),
    total_concession_paise BIGINT NOT NULL DEFAULT 0 CHECK (total_concession_paise >= 0),
    total_payable_paise BIGINT NOT NULL DEFAULT 0 CHECK (total_payable_paise >= 0),
    amount_paid_paise BIGINT NOT NULL DEFAULT 0 CHECK (amount_paid_paise >= 0),
    outstanding_paise BIGINT NOT NULL DEFAULT 0 CHECK (outstanding_paise >= 0),
    status TEXT NOT NULL CHECK (status IN ('pending', 'partially_paid', 'paid', 'overdue', 'refunded')) DEFAULT 'pending',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (student_id, academic_year_id)
);

CREATE TABLE IF NOT EXISTS student_fee_items (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    account_id UUID NOT NULL REFERENCES student_fee_accounts(id) ON DELETE CASCADE,
    category_id UUID NOT NULL REFERENCES fee_categories(id) ON DELETE RESTRICT,
    category_name TEXT NOT NULL,
    amount_paise BIGINT NOT NULL CHECK (amount_paise >= 0),
    due_date DATE
);

-- 6. Installment Schedules
CREATE TABLE IF NOT EXISTS fee_installments (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    account_id UUID NOT NULL REFERENCES student_fee_accounts(id) ON DELETE CASCADE,
    installment_no INTEGER NOT NULL,
    title TEXT NOT NULL,
    amount_paise BIGINT NOT NULL CHECK (amount_paise > 0),
    paid_paise BIGINT NOT NULL DEFAULT 0 CHECK (paid_paise >= 0),
    late_fee_paise BIGINT NOT NULL DEFAULT 0 CHECK (late_fee_paise >= 0),
    due_date DATE NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('pending', 'partially_paid', 'paid', 'overdue')) DEFAULT 'pending',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (account_id, installment_no)
);

-- 7. Scholarships & Fee Concessions
CREATE TABLE IF NOT EXISTS fee_concessions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    school_id UUID NOT NULL REFERENCES schools(id) ON DELETE CASCADE,
    account_id UUID NOT NULL REFERENCES student_fee_accounts(id) ON DELETE CASCADE,
    concession_type TEXT NOT NULL CHECK (concession_type IN ('sibling', 'merit', 'staff_child', 'financial_aid', 'management', 'waiver', 'custom')),
    discount_mode TEXT NOT NULL CHECK (discount_mode IN ('fixed', 'percentage')),
    discount_value BIGINT NOT NULL CHECK (discount_value >= 0),
    calculated_discount_paise BIGINT NOT NULL DEFAULT 0 CHECK (calculated_discount_paise >= 0),
    reason TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('pending', 'approved', 'rejected')) DEFAULT 'pending',
    requested_by UUID REFERENCES users(id) ON DELETE SET NULL,
    approved_by UUID REFERENCES users(id) ON DELETE SET NULL,
    approved_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- 8. Payment Gateway Orders (Idempotency & Online Payments)
CREATE TABLE IF NOT EXISTS payment_gateway_orders (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    school_id UUID NOT NULL REFERENCES schools(id) ON DELETE CASCADE,
    account_id UUID NOT NULL REFERENCES student_fee_accounts(id) ON DELETE CASCADE,
    installment_id UUID REFERENCES fee_installments(id) ON DELETE SET NULL,
    idempotency_key TEXT NOT NULL UNIQUE,
    gateway TEXT NOT NULL CHECK (gateway IN ('razorpay', 'cashfree')),
    gateway_order_id TEXT NOT NULL UNIQUE,
    amount_paise BIGINT NOT NULL CHECK (amount_paise > 0),
    currency TEXT NOT NULL DEFAULT 'INR',
    status TEXT NOT NULL CHECK (status IN ('created', 'paid', 'failed')) DEFAULT 'created',
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- 9. Fee Payments & Allocations
CREATE TABLE IF NOT EXISTS fee_payments (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    school_id UUID NOT NULL REFERENCES schools(id) ON DELETE CASCADE,
    account_id UUID NOT NULL REFERENCES student_fee_accounts(id) ON DELETE CASCADE,
    gateway_order_id UUID REFERENCES payment_gateway_orders(id) ON DELETE SET NULL,
    amount_paise BIGINT NOT NULL CHECK (amount_paise > 0),
    payment_mode TEXT NOT NULL CHECK (payment_mode IN ('upi', 'card', 'netbanking', 'cash', 'cheque', 'bank_transfer')),
    is_online BOOLEAN NOT NULL DEFAULT FALSE,
    transaction_ref TEXT UNIQUE,
    status TEXT NOT NULL CHECK (status IN ('processing', 'verified', 'failed', 'refunded')) DEFAULT 'verified',
    remarks TEXT,
    collected_by UUID REFERENCES users(id) ON DELETE SET NULL,
    verified_by UUID REFERENCES users(id) ON DELETE SET NULL,
    paid_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS payment_allocations (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    payment_id UUID NOT NULL REFERENCES fee_payments(id) ON DELETE CASCADE,
    installment_id UUID NOT NULL REFERENCES fee_installments(id) ON DELETE CASCADE,
    allocated_paise BIGINT NOT NULL CHECK (allocated_paise > 0)
);

-- 10. Payment Receipts (Auto-generated only for verified payments)
CREATE SEQUENCE IF NOT EXISTS fee_receipt_seq START 1001;

CREATE TABLE IF NOT EXISTS fee_receipts (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    school_id UUID NOT NULL REFERENCES schools(id) ON DELETE CASCADE,
    payment_id UUID NOT NULL UNIQUE REFERENCES fee_payments(id) ON DELETE RESTRICT,
    account_id UUID NOT NULL REFERENCES student_fee_accounts(id) ON DELETE CASCADE,
    receipt_number TEXT NOT NULL UNIQUE,
    amount_paid_paise BIGINT NOT NULL,
    remaining_balance_paise BIGINT NOT NULL,
    issued_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- 11. Refunds & Reversals (Never delete completed payments)
CREATE TABLE IF NOT EXISTS fee_refunds (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    school_id UUID NOT NULL REFERENCES schools(id) ON DELETE CASCADE,
    payment_id UUID NOT NULL REFERENCES fee_payments(id) ON DELETE RESTRICT,
    amount_paise BIGINT NOT NULL CHECK (amount_paise > 0),
    reason TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('pending', 'approved', 'rejected', 'processed')) DEFAULT 'pending',
    requested_by UUID REFERENCES users(id) ON DELETE SET NULL,
    approved_by UUID REFERENCES users(id) ON DELETE SET NULL,
    approved_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- 12. Fee Reminders & Audit Logs
CREATE TABLE IF NOT EXISTS fee_notifications (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    school_id UUID NOT NULL REFERENCES schools(id) ON DELETE CASCADE,
    account_id UUID NOT NULL REFERENCES student_fee_accounts(id) ON DELETE CASCADE,
    recipient_user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    schedule_type TEXT NOT NULL CHECK (schedule_type IN ('7_days_before', '2_days_before', 'due_date', '3_days_after', '10_days_after', 'manual')),
    message TEXT NOT NULL,
    sent_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS fee_audit_logs (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    school_id UUID REFERENCES schools(id) ON DELETE SET NULL,
    actor_id UUID REFERENCES users(id) ON DELETE SET NULL,
    action TEXT NOT NULL,
    entity_type TEXT NOT NULL,
    entity_id UUID NOT NULL,
    details JSONB NOT NULL DEFAULT '{}'::JSONB,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_fee_structures_school_year ON fee_structures(school_id, academic_year_id);
CREATE INDEX IF NOT EXISTS idx_student_fee_accounts_school ON student_fee_accounts(school_id, status);
CREATE INDEX IF NOT EXISTS idx_fee_installments_account_due ON fee_installments(account_id, due_date);
CREATE INDEX IF NOT EXISTS idx_fee_payments_school_paid ON fee_payments(school_id, paid_at DESC);
CREATE INDEX IF NOT EXISTS idx_fee_audit_logs_school_created ON fee_audit_logs(school_id, created_at DESC);
