-- Support individual announcements (optional recipient_user_id) in addition to role-targeted announcements
ALTER TABLE announcements
    ADD COLUMN IF NOT EXISTS recipient_user_id UUID REFERENCES users(id) ON DELETE CASCADE;

CREATE INDEX IF NOT EXISTS idx_announcements_recipient_created
    ON announcements(recipient_user_id, created_at DESC);
