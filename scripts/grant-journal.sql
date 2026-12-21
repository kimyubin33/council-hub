-- psql -v runtime_role=council_app -f scripts/grant-journal.sql
-- Run as the schema owner with the application's normal search_path.
-- The target is an existing, non-owner server role with basic application access.
-- The existing audit trigger takes a row lock on orgs, which requires SELECT
-- plus UPDATE on at least one orgs column. This script does not expand that grant.
\set ON_ERROR_STOP on
BEGIN;
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER
    ON journal_entries, journal_lines, period_closings, audit_log FROM :"runtime_role";
GRANT SELECT, INSERT ON journal_entries, journal_lines, period_closings, audit_log TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE (org_id) ON journal_writers TO :"runtime_role";
GRANT SELECT ON _sqlx_migrations TO :"runtime_role";
GRANT SELECT, INSERT ON accounts, receipts, receipt_deliveries, receipt_checks, receipt_losses, receipt_exclusions,
    binders, settlements, inspection_items, inspection_results TO :"runtime_role";
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER ON accounts, receipts, receipt_deliveries, receipt_checks,
    receipt_losses, receipt_exclusions, binders, settlements, inspection_items, inspection_results FROM :"runtime_role";
GRANT SELECT ON evidence_decisions, receipt_state, settlement_state, effective_reservations TO :"runtime_role";
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER ON budgets, budget_lines, budget_proposals,
    budget_changes, budget_reservations FROM :"runtime_role";
GRANT SELECT, INSERT ON budgets, budget_lines, budget_proposals, budget_changes TO :"runtime_role";
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER ON expense_requests FROM :"runtime_role";
GRANT SELECT, INSERT ON expense_requests, budget_reservations TO :"runtime_role";
GRANT SELECT ON budget_positions TO :"runtime_role";
GRANT SELECT ON ledger_scope, ledger_amounts TO :"runtime_role";
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER ON bank_statements, reconciliations FROM :"runtime_role";
GRANT SELECT, INSERT ON bank_statements, reconciliations TO :"runtime_role";
GRANT SELECT ON bank_postings, bank_current, bank_pairs, bank_results TO :"runtime_role";
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER ON closing_requests, closing_archives FROM :"runtime_role";
GRANT SELECT, INSERT ON closing_requests, closing_archives TO :"runtime_role";
GRANT SELECT, INSERT ON opening_requests, ledger_starts TO :"runtime_role";
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER ON opening_requests, ledger_starts FROM :"runtime_role";
GRANT SELECT ON closing_obligations TO :"runtime_role";
-- SELECT FOR NO KEY UPDATE requires one column privilege. The immutable
-- line trigger rejects all actual UPDATEs, including this column.
GRANT UPDATE (name) ON budget_lines TO :"runtime_role";
-- Room items can be moved to trash. The database enforces retention and
-- evidence references, and only a parent purge can remove a version.
GRANT SELECT, INSERT, DELETE, UPDATE (revision, updated_at, deleted_at, expires_at) ON files TO :"runtime_role";
GRANT SELECT, INSERT ON file_versions, file_links TO :"runtime_role";
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER ON file_versions, file_links FROM :"runtime_role";
GRANT SELECT ON evidence_files TO :"runtime_role";
GRANT SELECT, INSERT, DELETE ON file_cleanup TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE (through_seq) ON room_reads TO :"runtime_role";
GRANT SELECT, INSERT, DELETE ON message_likes TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE (revision) ON chat_changes TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE (file_version) ON messages TO :"runtime_role";
GRANT SELECT, INSERT ON message_versions TO :"runtime_role";
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER ON message_versions FROM :"runtime_role";
GRANT SELECT, INSERT, UPDATE (phase,position,revision,started_at,ended_at,posted_at,record_id) ON meetings TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE (attended,consent,seen_at,session_id,confirmed_at,deemed) ON meeting_members TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE (counts,closes_at,decision,decided_by) ON votes TO :"runtime_role";
GRANT SELECT, INSERT ON vote_participation, minutes_versions, meeting_tasks, record_versions TO :"runtime_role";
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER ON vote_participation, minutes_versions, meeting_tasks FROM :"runtime_role";
GRANT SELECT, INSERT, UPDATE (details,room_id,revision,deleted,updated_at) ON events TO :"runtime_role";
GRANT SELECT, INSERT ON event_reads TO :"runtime_role";
GRANT SELECT, INSERT, DELETE, UPDATE (session_id,fingerprint) ON calendar_feeds TO :"runtime_role";
GRANT SELECT, INSERT ON assigned_tasks TO :"runtime_role";
GRANT SELECT, INSERT ON work_notice_reads TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE (revision,completed_at) ON task_progress TO :"runtime_role";
GRANT SELECT ON work_items TO :"runtime_role";
GRANT SELECT, INSERT ON work_changes, work_exams TO :"runtime_role";
GRANT SELECT, INSERT ON council_schedules, weekly_notes, opinion_windows, agenda_opinions TO :"runtime_role";
GRANT SELECT ON council_weeks TO :"runtime_role";
GRANT SELECT ON council_state TO :"runtime_role";
GRANT SELECT ON rule_state TO :"runtime_role";
GRANT SELECT, INSERT ON rule_motions, rule_sponsors, rule_notices, rule_agenda, rule_results, rule_versions TO :"runtime_role";
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER ON rule_motions, rule_sponsors, rule_notices, rule_agenda, rule_results, rule_versions FROM :"runtime_role";
GRANT SELECT, INSERT ON council_cases, council_actions, council_agenda TO :"runtime_role";
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER ON council_cases, council_actions, council_agenda FROM :"runtime_role";
GRANT UPDATE (host,briefing) ON meetings TO :"runtime_role";
GRANT UPDATE (seat_role) ON meeting_members TO :"runtime_role";
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER ON council_schedules,weekly_notes,opinion_windows,agenda_opinions FROM :"runtime_role";
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER ON work_changes, work_exams FROM :"runtime_role";
GRANT EXECUTE ON FUNCTION work_stages(uuid,uuid) TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE (settings) ON user_preferences TO :"runtime_role";
GRANT SELECT, INSERT, DELETE, UPDATE (term_id,token,binding,delivered,next_attempt) ON push_devices TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE, DELETE ON pending_totp TO :"runtime_role";
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER, INSERT ON ai_usage FROM :"runtime_role";
GRANT SELECT, INSERT (id,org_id,term_id,created_by,task,provider,model,created_at,reserved_won),
    UPDATE (state,finished_at,input_tokens,output_tokens,cost_won,reserved_won) ON ai_usage TO :"runtime_role";
GRANT EXECUTE ON FUNCTION ai_month(uuid,timestamptz), ai_limits(uuid) TO :"runtime_role";
COMMIT;
